//! 3D navigation using the pure Rust Recast/Detour port `navmesh-rs`.
//!
//! The crate supplies voxelization, clearance/ledge filtering, erosion, regions,
//! tiled polygons, A* and funnel queries without Bevy, C++ or an async runtime.
//! Landmass needs a separate baker; Polyanya needs adaptation for 3D surfaces;
//! oxidized_navigation is a Bevy plugin. Recast bindings need a native toolchain.
//! This wrapper keeps the established algorithm in one dependency.
//!
//! Dynamic obstacles (boxes turned by a yaw, cylinders, convex prisms)
//! conservatively disable the polygons whose bounds they overlap (grown by the
//! baked agent clearance). Opt-in carving (`NavBakeSettings::carving`, then
//! `NavObstacle3D::carve`) rebuilds cached heightfield layers, detail heights
//! included.
//! The game moves the agents every tick (`systems::step_navmesh3d`), headless servers included.
//! Agents directly own their Transform3D: do not also attach a physics body or
//! character controller. Agents avoid each other unless they opt out. Bake for the largest
//! agent radius/height; agents larger than that radius are stopped.

#![deny(missing_docs)]

use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::orders::{Groups, Part};
use crate::render::MeshData;
use area::{Filters, is_plain};
pub use area::{NavArea, NavRules, NavZone};
use changes::{Area, Changes, Layout};
use glam::{Vec2, Vec3};
use link::{Crossing, Links};
pub use link::{NavCrossing, NavLink, NavLinkKind};
use navmesh_rs::crowd::world::{AgentHandle, CrowdWorld, CrowdWorldParams, Goal, MAX_WORLD_AGENTS};
use navmesh_rs::{Budget, Budgeted, Limits, Workspace, bake, crowd, detour, recast, tilecache};
use ponko_ecs::Component;
use ponko_ecs::{Entity, World};
use rebake::Level;
pub(crate) use rollback::keep_in_snapshots;
use serde::{Deserialize, Serialize};
use shape::Footprint;
pub use shape::{NavConvexPolygon, NavObstacleShape};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod area;
mod carve;
mod changes;
mod link;
mod order;
mod rebake;
mod rollback;
mod save;
mod shape;
mod solid;

#[cfg(fuzzing)]
#[doc(hidden)]
pub use save::fuzz_navmesh;

/// Numbers the meshes, so an agent notices that its route is on another one.
static NEXT_MESH: AtomicU64 = AtomicU64::new(1);

/// Search nodes and corridor polygons one path may use.
const SEARCH_LIMIT: usize = 8192;

/// World-space, counter-clockwise triangle soup; include walls and ceilings too.
///
/// A source that is one closed shape without dents, such as a box, a ball or a
/// rock, is solid: a floor that goes on inside it isn't walkable there. So give
/// each such thing a source of its own.
/// ```
/// use ponko::prelude::*;
/// let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
/// assert_eq!(source.triangles.len(), 2);
/// ```
#[derive(Clone, Debug, Default)]
pub struct NavSource {
    /// World-space triangles, facing up for walkable floors.
    /// ```
    /// use ponko::prelude::*;
    /// let triangles = vec![[Vec3::ZERO, Vec3::Z, Vec3::X]];
    /// let source = ponko::nav::NavSource { triangles, ..Default::default() };
    /// assert_eq!(source.triangles.len(), 1);
    /// ```
    pub triangles: Vec<[Vec3; 3]>,
    /// What kind of ground the triangles are.
    pub area: NavArea,
    /// Pieces of the level whose ground, whatever source it is of, is of
    /// another kind.
    pub zones: Vec<NavZone>,
}
impl NavSource {
    /// Transforms mesh triangles to world space, preserving winding under mirrors.
    /// Invalid indices are rejected later by returning an invalid source to `bake`.
    /// ```
    /// use ponko::prelude::*;
    /// let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(8.0), ponko::d3::Transform::at(Vec3::Y));
    /// assert_eq!(source.triangles[0][0].y, 1.0);
    /// ```
    #[must_use]
    pub fn from_mesh(mesh: &MeshData, transform: Transform3D) -> Self {
        let mut triangles = Vec::with_capacity(mesh.indices.len() / 3);
        if !mesh.indices.len().is_multiple_of(3) {
            return Self::from_triangles(vec![[Vec3::NAN; 3]]);
        }
        for indices in mesh.indices.as_chunks::<3>().0 {
            let mut tri = [Vec3::ZERO; 3];
            for (v, &index) in tri.iter_mut().zip(indices) {
                let Some(&p) = mesh.positions.get(index as usize) else {
                    return Self::from_triangles(vec![[Vec3::NAN; 3]]);
                };
                *v = transform.position + transform.rotation * (p * transform.scale);
            }
            if transform.scale.element_product() < 0.0 {
                tri.swap(1, 2);
            }
            triangles.push(tri);
        }
        Self::from_triangles(triangles)
    }

    /// Every collider in the world that stands still, as
    /// [`NavMesh::bake_level`](NavMesh3D::bake_level) takes them.
    #[cfg(feature = "physics3d")]
    pub fn from_level(ctx: &mut Ctx) -> Vec<Self> {
        crate::physics3d_impl::nav::level_sources(ctx)
    }

    fn from_triangles(triangles: Vec<[Vec3; 3]>) -> Self {
        Self {
            triangles,
            ..Self::default()
        }
    }

    /// The same geometry as another kind of ground: a road, a pond.
    #[must_use]
    pub fn with_area(mut self, area: NavArea) -> Self {
        self.area = area;
        self
    }

    /// No geometry, but another kind of ground where `zone` is.
    #[must_use]
    pub fn zone(zone: NavZone) -> Self {
        Self {
            zones: vec![zone],
            ..Self::default()
        }
    }
}

/// Bake clearances in world units, with slopes in degrees. +Y is up.
/// Height/radius round up to cells; climb rounds down, so clearance is conservative.
/// ```
/// use ponko::prelude::*;
/// let settings = ponko::nav::NavBakeSettings::default().with_agent_radius(0.4);
/// assert!(settings.agent_height > 1.0);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct NavBakeSettings {
    /// Horizontal clearance; defaults to 0.3.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().agent_radius, 0.3);
    /// ```
    pub agent_radius: f32,
    /// Minimum free height; defaults to 1.8.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().agent_height, 1.8);
    /// ```
    pub agent_height: f32,
    /// The highest step on a path, as a character's
    /// [`step_height`](crate::d3::Character::step_height); defaults to 0.35.
    /// It counts in whole cells, rounded down, so it must be at least
    /// `cell_height`.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().step_height, 0.35);
    /// ```
    pub step_height: f32,
    /// The steepest walkable slope in radians, below a quarter turn;
    /// defaults to 45°.
    ///
    /// The baker sees a slope as small steps, one per cell: a slope that
    /// rises more than `step_height` over two cells is left out as well, so
    /// steep slopes need a small `cell_size`.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().max_slope, 45f32.to_radians());
    /// ```
    pub max_slope: f32,
    /// Horizontal voxel width; defaults to 0.16.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().cell_size, 0.16);
    /// ```
    pub cell_size: f32,
    /// Vertical voxel height; defaults to 0.05. A level can be 8191 of them
    /// high. Agents stand on the level's largest flat floor, and on every floor
    /// that is whole cells above or below it; on other ground they can be up
    /// to one cell above it.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().cell_height, 0.05);
    /// ```
    pub cell_height: f32,
    /// Tile width in cells (8..=255); smaller tiles localize carving. Defaults to
    /// 40 (6.4 m at the default cell size). A navmesh holds at most 16,384 tiles,
    /// so this is a minimum: the baker grows it, up to 255, for levels that would
    /// need more (about 0.8 km square at the defaults, up to 5.2 km). Beyond that,
    /// raise `cell_size`.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::nav::NavBakeSettings::default().tile_size, 40);
    /// ```
    pub tile_size: u32,
    /// Keep per-tile heightfield layers so `NavObstacle3D::carve` can cut real
    /// holes at runtime; defaults to false.
    ///
    /// Layers cost extra bake time and memory, so they are built only when asked
    /// for. Without them a `carve` obstacle falls back to the conservative
    /// polygon-AABB blocking of ordinary obstacles. With them the whole mesh comes
    /// from the layer pipeline (no separate polygon bake), so a carving bake costs
    /// about one pass over the level, not two.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(!ponko::nav::NavBakeSettings::default().carving);
    /// ```
    pub carving: bool,
}

impl NavBakeSettings {
    /// The settings for this character: its radius, height, steepest slope
    /// and highest step, with cells small enough that no path leads it to a
    /// step or a slope it can't climb.
    ///
    /// The baker measures heights in cells, so it is careful: a step a bit
    /// lower than the highest one may count as too high. A character with a
    /// `step_height` near 0 gets no steep slopes either, as the baker sees a
    /// slope as small steps.
    ///
    /// For characters of several sizes on one mesh, give it the largest
    /// radius and height and the smallest step and slope of them. The
    /// scale of the character's entity isn't part of a [`Character`]: give
    /// a character of the size it has in the world.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::nav::{NavBakeSettings, NavSource};
    /// let hero = ponko::d3::Character::new(1.8, 0.3);
    /// let floor = NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let nav = ponko::d3::NavMesh::bake(&[floor], NavBakeSettings::for_character(&hero)).unwrap();
    /// assert!(nav.find_path(vec3(-3.0, 0.0, 0.0), vec3(3.0, 0.0, 0.0)).is_ok());
    /// ```
    ///
    /// [`Character`]: crate::d3::Character
    #[cfg(feature = "physics3d")]
    #[must_use]
    pub fn for_character(character: &crate::d3::Character) -> Self {
        let usual = Self::default();
        let step = character.step_height.max(0.0);
        let cell_height = (step / 8.0).clamp(0.02, usual.cell_height);
        // Heights are rounded to cells, so two that differ by `n` cells can
        // be nearly `n + 1` apart.
        let cells = ((step / cell_height + 1e-3).floor() - 1.0).max(0.0);
        let climb = cells * cell_height;
        // A slope may rise that much over two cells.
        let slope = ponko_base::same_maths::tan(character.max_slope).max(0.0);
        let cell_size = (0.99 * climb / (2.0 * slope)).clamp(0.1, usual.cell_size);
        let tile = usual.tile_size as f32 * usual.cell_size;
        Self {
            agent_radius: character.radius,
            agent_height: character.height.max(2.0 * character.radius),
            // The half keeps it from rounding to one cell less.
            step_height: if cells > 0.0 { climb + 0.5 * cell_height } else { 0.0 },
            max_slope: character.max_slope,
            cell_size,
            cell_height,
            tile_size: (tile / cell_size).round() as u32,
            ..usual
        }
    }

    /// The same, with [`agent_radius`](Self::agent_radius) set to `agent_radius`.
    #[must_use]
    pub const fn with_agent_radius(mut self, agent_radius: f32) -> Self {
        self.agent_radius = agent_radius;
        self
    }

    /// The same, with [`agent_height`](Self::agent_height) set to `agent_height`.
    #[must_use]
    pub const fn with_agent_height(mut self, agent_height: f32) -> Self {
        self.agent_height = agent_height;
        self
    }

    /// The same, with [`step_height`](Self::step_height) set to `step_height`.
    #[must_use]
    pub const fn with_step_height(mut self, step_height: f32) -> Self {
        self.step_height = step_height;
        self
    }

    /// The same, with [`max_slope`](Self::max_slope) set to `max_slope`, in
    /// radians.
    #[must_use]
    pub const fn with_max_slope(mut self, max_slope: f32) -> Self {
        self.max_slope = max_slope;
        self
    }

    /// The same, with [`cell_size`](Self::cell_size) set to `cell_size`.
    #[must_use]
    pub const fn with_cell_size(mut self, cell_size: f32) -> Self {
        self.cell_size = cell_size;
        self
    }

    /// The same, with [`cell_height`](Self::cell_height) set to `cell_height`.
    #[must_use]
    pub const fn with_cell_height(mut self, cell_height: f32) -> Self {
        self.cell_height = cell_height;
        self
    }

    /// The same, with [`tile_size`](Self::tile_size) set to `tile_size`.
    #[must_use]
    pub const fn with_tile_size(mut self, tile_size: u32) -> Self {
        self.tile_size = tile_size;
        self
    }

    /// The same, with [`carving`](Self::carving) set to `carving`.
    #[must_use]
    pub const fn with_carving(mut self, carving: bool) -> Self {
        self.carving = carving;
        self
    }
}
impl Default for NavBakeSettings {
    fn default() -> Self {
        Self {
            agent_radius: 0.3,
            agent_height: 1.8,
            step_height: 0.35,
            max_slope: 45f32.to_radians(),
            cell_size: 0.16,
            cell_height: 0.05,
            tile_size: 40,
            carving: false,
        }
    }
}

/// Invalid input, resource limits or a Recast/Detour failure. No partial mesh is returned.
/// ```
/// use ponko::prelude::*;
/// let error = ponko::d3::NavMesh::bake(&[], ponko::nav::NavBakeSettings::default()).err().unwrap();
/// assert!(!error.to_string().is_empty());
/// ```
#[derive(Debug)]
pub struct NavBakeError(String);
impl std::fmt::Display for NavBakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NavBakeError {}

impl From<NavBakeError> for crate::error::Error {
    fn from(e: NavBakeError) -> Self {
        Self::new(crate::error::ErrorKind::Invalid, e.to_string())
    }
}

/// Why [`NavMesh::find_path`](NavMesh3D::find_path) has no path.
/// ```
/// use ponko::nav::NavPathError;
/// assert_eq!(NavPathError::NoRoute.to_string(), "no route leads there on the navigation mesh");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NavPathError {
    /// Nothing leads from one end to the other, or an end isn't near a
    /// walkable, unblocked surface.
    NoRoute,
    /// The search gave up at 8192 polygons, so there may be a way: ask for a
    /// nearer point, or bake with larger tiles or cells.
    SearchLimit,
}
impl std::fmt::Display for NavPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoRoute => "no route leads there on the navigation mesh",
            Self::SearchLimit => "the path search gave up at its limit of 8192 polygons",
        })
    }
}
impl std::error::Error for NavPathError {}
fn error(value: impl std::fmt::Display) -> NavBakeError {
    NavBakeError(value.to_string())
}

/// Cells a level can be high (the backend keeps heights in 13 bits).
const MAX_HEIGHT_CELLS: f32 = 8191.0;
/// Most tiles one navmesh holds (the backend's tile reference layout).
const MAX_TILES: usize = 1 << 14;

/// The tile slots of a mesh whose grid has `tiles`: the links get some too.
fn slots(tiles: i32, carving: bool) -> i32 {
    // A carving bake has a tile for each layer.
    (tiles * if carving { 4 } else { 2 }).max(64)
}
/// Working memory one tile may use while baking.
const TILE_WORKING_BYTES: usize = 64 << 20;
/// Work units (span, cell and vertex visits) one tile may use.
const TILE_WORK: u64 = 100_000_000;
/// Headroom for input bucketing and bookkeeping, before the per-tile output.
const SETUP_BYTES: usize = 2 << 30;

/// Turns a backend bake failure into a message naming the limit and the setting.
fn bake_error(e: &bake::BakeError, s: &NavBakeSettings) -> NavBakeError {
    use navmesh_rs::Error;
    let at = e.tile.map_or_else(String::new, |[x, z]| format!(" in tile ({x}, {z})"));
    let advice = format!(
        "lower NavBakeSettings::tile_size (now {}) or raise cell_size (now {})",
        s.tile_size, s.cell_size
    );
    match &e.error {
        Error::LimitExceeded => error(format!(
            "navigation bake limit exceeded{at}: a tile needs more than {} MiB of working memory, \
             {} million work units or its output size cap; {advice}",
            TILE_WORKING_BYTES >> 20,
            TILE_WORK / 1_000_000
        )),
        Error::FormatLimit(what) => error(format!("navigation bake format limit{at}: {what}; {advice}")),
        Error::SizeOverflow => error(format!("navigation bake size overflow{at}; {advice}")),
        other => error(format!("navigation bake failed{at}: {other}")),
    }
}

/// Rejects bake settings that cannot make a navmesh (also what a loaded file's
/// settings must satisfy).
fn check_settings(s: &NavBakeSettings) -> Result<(), NavBakeError> {
    if ![
        s.agent_radius,
        s.agent_height,
        s.step_height,
        s.max_slope,
        s.cell_size,
        s.cell_height,
    ]
    .iter()
    .all(|x| x.is_finite())
        || s.agent_radius < 0.0
        || s.agent_height <= 0.0
        || s.step_height < 0.0
        || s.max_slope < 0.0
        || s.cell_size.max(s.cell_height) > 1.0e6
        || s.cell_size <= 0.0
        || s.cell_height <= 0.0
        || !(8..=255).contains(&s.tile_size)
    {
        return Err(error(format!("invalid navigation bake settings: {s:?}")));
    }
    if s.max_slope >= std::f32::consts::FRAC_PI_2 {
        return Err(error(format!(
            "NavBakeSettings::max_slope is in radians, below a quarter turn, and is {0}: use {0}f32.to_radians()",
            s.max_slope
        )));
    }
    Ok(())
}

/// The highest step in whole cells. Two numbers that divide evenly give the
/// whole number, not one less for the rounding of floats.
fn step_cells(s: &NavBakeSettings) -> i32 {
    (s.step_height / s.cell_height + 1e-3).floor() as i32
}

/// Every polygon of every tile with its bounds, in tile order, into `out`.
fn collect_polygon_bounds(mesh: &detour::NavMesh, out: &mut Vec<PolygonBounds>) {
    out.clear();
    for i in 0..mesh.max_tiles() as usize {
        let (Some(tile), Some(base)) = (mesh.tile(i), mesh.poly_ref_base(i)) else {
            continue;
        };
        if tile.header.layer == link::LINK_LAYER {
            continue;
        }
        for (j, poly) in tile.polys.iter().enumerate() {
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = Vec3::splat(f32::NEG_INFINITY);
            for &v in &poly.verts[..poly.vert_count as usize] {
                let at = v as usize * 3;
                let p = Vec3::from_slice(&tile.verts[at..at + 3]);
                min = min.min(p);
                max = max.max(p);
            }
            out.push(PolygonBounds {
                reference: base | j as detour::PolyRef,
                open: NavArea::flag_of(poly.area()),
                min,
                max,
            });
        }
    }
}

struct PolygonBounds {
    reference: detour::PolyRef,
    /// Its flags unless it is blocked.
    open: u16,
    min: Vec3,
    max: Vec3,
}

/// Tiled navmesh resource. Replace it with a new bake and every agent plans again.
/// Queries reject partial or truncated paths. Same ordered inputs yield the same
/// results; the backend's `libm` feature removes platform libm differences.
/// ```
/// use ponko::prelude::*;
/// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
/// let nav = ponko::d3::NavMesh::bake(&[floor], ponko::nav::NavBakeSettings::default()).unwrap();
/// assert!(nav.find_path(Vec3::ZERO, Vec3::X).is_ok());
/// ```
pub struct NavMesh3D {
    // Keep the ECS resource's box in place while querying components. Moving this
    // owned state out and back avoids a boxed resource allocation on every tick.
    state: Option<NavState>,
    /// The game itself stepped it, since the engine last looked.
    stepped: bool,
}

struct NavState {
    mesh: detour::NavMesh,
    settings: NavBakeSettings,
    polygons: Vec<PolygonBounds>,
    obstacles: Vec<NavObstacle3D>,
    scratch: Vec<NavObstacle3D>,
    /// Footprints of the blocking obstacles, kept to avoid reallocating.
    footprints: Vec<Footprint>,
    /// What each kind of ground costs whom.
    filters: Filters,
    links: Links,
    /// What the obstacles close, and what opened since an agent last looked.
    changes: Changes,
    /// Closed areas being gathered, kept to avoid reallocating.
    closed: Vec<Area>,
    crowd: Option<CrowdWorld>,
    crowd_seen: Vec<bool>,
    crowd_owners: Vec<Option<Entity>>,
    /// The orders on their way, kept to avoid reallocating.
    groups: Groups,
    crowd_stats: NavCrowdStats,
    /// Which ground this is: another after a part of it was baked again.
    ground: u64,
    /// It was said that an agent isn't on this mesh.
    told_off_mesh: bool,
    /// Routes planned for agents, for the tests that count them.
    #[cfg(test)]
    plans: usize,
    /// [`NavMesh3D::hash_inputs`] of what this mesh was baked from.
    input_hash: u64,
    /// Present only when baked with `NavBakeSettings::carving`.
    cache: Option<carve::LayerCache>,
    /// The carving obstacles the cached layers are rebuilt with, in order.
    carved: Vec<NavObstacle3D>,
    carve_failed: bool,
    /// Where the mesh's own zero is in the coordinates it was baked from:
    /// a bake is measured from the middle of its sources on a
    /// [`BAKE_GRID`] grid (zero for sources around zero), so the mesh, its
    /// queries and its crowd's avoidance work in small numbers however far
    /// from zero the level is. Saved with the bake.
    origin: Vec3,
    /// A game point less the same point of the mesh: minus `origin` after
    /// the bake, and further by however far the world origin has shifted
    /// since ([`ponko::origin::shift`](crate::origin::shift)). The mesh
    /// keeps its own coordinates; positions are turned at every way in and
    /// out (queries, agents, obstacles), so nothing is baked again.
    offset: Vec3,
    /// How many tiles the bake had along x and z.
    grid: [i32; 2],
}

/// The grid a bake's own zero snaps to, in metres (see `NavState::origin`):
/// any source point near the middle less it is exact in `f32`.
const BAKE_GRID: f32 = 1024.0;

/// Where a bake of `verts` (x, y, z after each other) measures from: the
/// middle of their bounds across the ground on a [`BAKE_GRID`] grid, height
/// zero; zero for sources within half a grid step of zero.
fn bake_origin(verts: &[f32]) -> Vec3 {
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for p in verts.as_chunks::<3>().0 {
        let p = Vec3::from_array(*p);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let middle = (lo.as_dvec3() + hi.as_dvec3()) * 0.5;
    let snap = |v: f64| ((v / f64::from(BAKE_GRID)).round() * f64::from(BAKE_GRID)) as f32;
    Vec3::new(snap(middle.x), 0.0, snap(middle.z))
}
/// What the crowd of a [`NavMesh`](NavMesh3D) has done since it was baked,
/// from [`NavMesh::crowd_stats`](NavMesh3D::crowd_stats). All three only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NavCrowdStats {
    /// Crowd steps run: one a tick while any agent has
    /// [`avoidance`](NavAgent3D::avoidance) on, more when a long tick is split
    /// into 60 Hz steps (at most 64).
    pub steps: u64,
    /// Agents moved, added up over the steps: 500 agents for 60 steps is
    /// 30 000.
    pub agent_steps: u64,
    /// The navigation backend's work units, added up over the steps: path
    /// corridor upkeep, neighbour and wall queries, steering and velocity
    /// sampling. Each agent looks at a bounded number of neighbours, so for
    /// crowds of the same density `work / agent_steps` stays about the same
    /// however many agents there are; a step that grew with the square of the
    /// agents would multiply it.
    pub work: u64,
}

impl NavMesh3D {
    /// Bakes ordered world triangles with bounded backend memory/work budgets.
    /// Empty triangle soups and nonfinite inputs are errors; an entirely steep
    /// surface successfully produces an empty, unqueryable mesh.
    ///
    /// # Errors
    ///
    /// A [`NavBakeError`] for an empty triangle list, nonfinite vertices or
    /// settings, or a source or setting beyond the bake's limits.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// assert!(ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).is_ok());
    /// ```
    pub fn bake(sources: &[NavSource], settings: NavBakeSettings) -> Result<Self, NavBakeError> {
        NavState::bake(sources, settings).map(|state| Self {
            state: Some(state),
            stepped: false,
        })
    }
    /// Bakes the level that is in the world: every solid
    /// [`d3::Collider`](crate::d3::Collider) that stands still (alone, or with
    /// a [`RigidBody::fixed`](crate::d3::RigidBody::fixed)) and every
    /// [`d3::TerrainCollider`](crate::d3::TerrainCollider). What foes should
    /// walk around needs a collider, as it does to stop the player; sensors,
    /// characters and moving bodies are left out (a [`NavArea`] on an entity
    /// makes its collider that kind of ground, and its sensor a zone). Call it
    /// after the level was loaded; [`NavSource::from_level`] is its first half,
    /// for a bake on another thread or of a [part](Self::rebake):
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// use ponko::nav::NavBakeSettings;
    ///
    /// fn enter(ctx: &mut Ctx, level: &str) -> Result<(), Error> {
    ///     ctx.load_scene(level)?;
    ///     let mesh = d3::NavMesh::bake_level(ctx, NavBakeSettings::default()).expect("a floor");
    ///     ctx.world.insert_resource(mesh);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`bake`](Self::bake): a level without such colliders has no
    /// triangles.
    #[cfg(feature = "physics3d")]
    pub fn bake_level(ctx: &mut Ctx, settings: NavBakeSettings) -> Result<Self, NavBakeError> {
        Self::bake(&NavSource::from_level(ctx), settings)
    }
    /// Calls `f` with both ends of every polygon edge (shared edges once per
    /// polygon), for debug drawing's navmesh view.
    pub(crate) fn for_each_edge(&self, mut f: impl FnMut(Vec3, Vec3)) {
        let Some(state) = &self.state else { return };
        let mesh = &state.mesh;
        for i in 0..mesh.max_tiles() as usize {
            let Some(tile) = mesh.tile(i) else { continue };
            if tile.header.layer == link::LINK_LAYER {
                continue;
            }
            let at = |v: u16| {
                let i = v as usize * 3;
                Vec3::from_slice(&tile.verts[i..i + 3]) - state.offset
            };
            for poly in &tile.polys {
                let verts = &poly.verts[..poly.vert_count as usize];
                for (k, &v) in verts.iter().enumerate() {
                    f(at(v), at(verts[(k + 1) % verts.len()]));
                }
            }
        }
        for link in state.links.open() {
            f(link.from - state.offset, link.to - state.offset);
        }
    }
    /// Nearest unblocked surface within a Euclidean distance, including Y.
    /// ```
    /// use ponko::prelude::*;
    /// # let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// # let nav = ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap();
    /// assert!(nav.sample_position(Vec3::Y, 2.0).is_some());
    /// ```
    #[must_use]
    pub fn sample_position(&self, point: Vec3, max_distance: f32) -> Option<Vec3> {
        let state = self.state.as_ref()?;
        let o = state.offset;
        state.sample_position(point + o, max_distance).map(|p| p - o)
    }
    /// Complete string-pulled corners; endpoints must be within two cells of a
    /// surface horizontally and `step_height + two cell heights` vertically.
    /// Never Detour's partial route.
    ///
    /// # Errors
    ///
    /// [`NavPathError::NoRoute`] when nothing leads there, and
    /// [`NavPathError::SearchLimit`] when the search gave up before it knew.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// # let nav = ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap();
    /// assert!(nav.find_path(Vec3::ZERO, Vec3::X * 2.0).is_ok());
    /// let off_the_floor = nav.find_path(Vec3::ZERO, Vec3::X * 50.0);
    /// assert_eq!(off_the_floor, Err(ponko::nav::NavPathError::NoRoute));
    /// ```
    pub fn find_path(&self, from: Vec3, to: Vec3) -> Result<Vec<Vec3>, NavPathError> {
        let state = self.state.as_ref().ok_or(NavPathError::NoRoute)?;
        let o = state.offset;
        let mut path = state.find_path(from + o, to + o, state.filters.get(0).clone())?;
        for p in &mut path {
            *p -= o;
        }
        Ok(path)
    }
    /// [`find_path`](Self::find_path) for an agent with `rules`.
    ///
    /// # Errors
    ///
    /// As [`find_path`](Self::find_path).
    pub fn find_path_for(&self, from: Vec3, to: Vec3, rules: &NavRules) -> Result<Vec<Vec3>, NavPathError> {
        let state = self.state.as_ref().ok_or(NavPathError::NoRoute)?;
        let o = state.offset;
        let mut path = state.find_path(from + o, to + o, state.filters.of(rules))?;
        for p in &mut path {
            *p -= o;
        }
        Ok(path)
    }
    /// Makes a metre on `area` count as `cost` metres when an agent chooses its
    /// way: 0.5 for a road it prefers, 5 for mud it avoids unless the way
    /// around is long. Everything costs 1 at first. It doesn't change how fast
    /// they go. Agents plan again.
    ///
    /// Not part of a saved mesh: set it again after loading. A cost that isn't
    /// a positive number is ignored.
    ///
    /// ```
    /// use ponko::nav::{NavArea, NavZone};
    /// use ponko::prelude::*;
    /// const MUD: NavArea = NavArea::new(1);
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
    /// let mud = NavZone::cuboid(Vec3::ZERO, vec3(4.0, 1.0, 8.0), MUD).unwrap();
    /// let sources = [floor, ponko::nav::NavSource::zone(mud)];
    /// let mut nav = ponko::d3::NavMesh::bake(&sources, Default::default()).unwrap();
    /// let (a, b) = (vec3(-6.0, 0.0, 0.0), vec3(6.0, 0.0, 0.0));
    /// assert!(nav.find_path(a, b).unwrap().len() == 2, "straight through");
    /// nav.set_area_cost(MUD, 10.0);
    /// assert!(nav.find_path(a, b).unwrap().len() > 2, "around it");
    /// ```
    pub fn set_area_cost(&mut self, area: NavArea, cost: f32) {
        if let Some(state) = &mut self.state
            && cost.is_finite()
            && cost > 0.0
            && state.filters.set_cost(area, cost)
        {
            state.changes.all();
        }
    }
    /// What a metre on `area` counts as.
    #[must_use]
    pub fn area_cost(&self, area: NavArea) -> f32 {
        self.state.as_ref().map_or(1.0, |s| s.filters.cost(area))
    }
    /// Puts `links` onto the mesh for queries without the step system, which
    /// otherwise takes them from the world's [`NavLink`]s and replaces these.
    pub fn set_links(&mut self, links: &[NavLink]) {
        if let Some(state) = &mut self.state {
            let o = state.offset;
            state.links.scratch.clear();
            state.links.scratch.extend((0..).zip(links).map(|(id, link)| {
                let mut link = *link;
                link.shift_origin(-o);
                link::Kept::new(id, None, link)
            }));
            state.sync_links();
        }
    }
    /// Replaces the world-space obstacles, restoring polygons when obstacles
    /// leave. Invalid obstacles fail closed by blocking every polygon. Overlap
    /// tests use polygon bounds against each obstacle's footprint, so a thin
    /// obstacle can close a much larger area. Carving obstacles instead queue
    /// cached-layer rebuilds; call `update_carving` to advance them.
    /// The sim system owns this list when registered: it gathers obstacle components.
    /// ```
    /// use ponko::prelude::*;
    /// # let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// # let mut nav = ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap();
    /// nav.set_obstacles(&[ponko::d3::NavObstacle::cuboid(Vec3::ZERO, Vec3::splat(40.0))]);
    /// assert!(nav.find_path(Vec3::ZERO, Vec3::X).is_err());
    /// nav.set_obstacles(&[]);
    /// ```
    pub fn set_obstacles(&mut self, obstacles: &[NavObstacle3D]) {
        if let Some(state) = &mut self.state {
            if state.offset == Vec3::ZERO {
                state.set_obstacles(obstacles);
            } else {
                let moved: Vec<_> = obstacles.iter().map(|o| o.moved(state.offset)).collect();
                state.set_obstacles(&moved);
            }
        }
    }
    /// The world origin moved by `delta` (`origin::shift`): the mesh's own
    /// coordinates stay, and the game's are measured `delta` further.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        if let Some(state) = &mut self.state {
            state.offset += delta;
        }
    }
    /// Rebuilds at most `budget` cached layers; returns the number of update steps.
    /// Call once per frame for manually managed meshes. The sim system uses one.
    ///
    /// # Errors
    ///
    /// A [`NavBakeError`] if rebuilding a layer fails. Layers not yet rebuilt
    /// stay queued.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let mut nav = ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap();
    /// assert_eq!(nav.update_carving(1).unwrap(), 0);
    /// ```
    pub fn update_carving(&mut self, budget: usize) -> Result<usize, NavBakeError> {
        self.state.as_mut().map_or(Ok(0), |s| s.update_carving(budget))
    }
    /// What the crowd has done since this mesh was baked: the steps
    /// [`step_navmesh3d`] ran for agents with
    /// [`avoidance`](NavAgent3D::avoidance), how many agents they moved and the
    /// work they took. Counts, not times, so a test can tell "every agent
    /// moved every tick, and the work per agent didn't grow with the crowd"
    /// on a machine of any speed and any load.
    /// ```
    /// use ponko::prelude::*;
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
    /// let world = Game::new("crowd", 1, 1).fixed_hz(60).run_headless_with(10, |ctx| {
    ///     ctx.world.insert_resource(ponko::d3::NavMesh::bake(&[floor], ponko::nav::NavBakeSettings::default()).unwrap());
    ///     let agent = ponko::d3::NavAgent { avoidance: true, destination: Some(Vec3::X * 5.0), ..Default::default() };
    ///     ctx.world.spawn((ponko::d3::Transform::default(), agent));
    /// });
    /// let stats = world.resource::<ponko::d3::NavMesh>().crowd_stats();
    /// assert_eq!((stats.steps, stats.agent_steps), (10, 10));
    /// ```
    #[must_use]
    pub fn crowd_stats(&self) -> NavCrowdStats {
        self.state
            .as_ref()
            .map_or_else(NavCrowdStats::default, |s| s.crowd_stats)
    }
    /// Whether queued carving updates remain.
    /// ```
    /// # use ponko::prelude::*;
    /// let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let nav = ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap();
    /// assert!(!nav.carving_pending());
    /// ```
    pub fn carving_pending(&self) -> bool {
        self.state.as_ref().is_some_and(NavState::carving_pending)
    }
}

impl NavState {
    fn bake(sources: &[NavSource], settings: NavBakeSettings) -> Result<Self, NavBakeError> {
        Self::bake_from(sources, settings, None)
    }

    /// [`bake`](Self::bake) measured from `origin`, or (`None`) from the
    /// middle of the sources (see [`origin`](Self::origin)).
    fn bake_from(sources: &[NavSource], settings: NavBakeSettings, origin: Option<Vec3>) -> Result<Self, NavBakeError> {
        let s = settings;
        check_settings(&s)?;
        let level = Level::gather(sources, &s, origin)?;
        let heights = level.heights(None, &s)?;
        if s.step_height > 0.0 && step_cells(&s) == 0 {
            ponko_base::say!(
                Warn,
                "warning: NavBakeSettings::cell_height ({}) is larger than step_height ({}): no path leads up a step or a slope. \
                 Use NavBakeSettings::for_character, or a smaller cell_height",
                s.cell_height,
                s.step_height
            );
        }
        let grid = carve::TileGrid::new(&level.verts, &s)?.with_bottom(heights.0);
        let config = rebake::config(&s, &grid);
        let volumes = level.volumes();
        let input = level.input(&volumes);
        let (mesh, cache) = if s.carving {
            let (mesh, cache) = carve::bake_layers(&input, &s, &config, &grid, heights)?;
            (mesh, Some(cache))
        } else {
            let tiles = grid
                .bake(&input, &config, &grid.keys(), heights)
                .map_err(|e| bake_error(&e, &s))?;
            let layout = grid.layout();
            let mut mesh = detour::NavMesh::new(&detour::NavMeshParams {
                max_tiles: slots(layout.max_tiles, false),
                ..layout
            })
            .map_err(error)?;
            for data in tiles.into_iter().filter_map(|t| t.data) {
                mesh.add_tile(data).map_err(error)?;
            }
            (mesh, None)
        };
        Ok(Self::assemble(
            mesh,
            settings,
            cache,
            NavMesh3D::hash_inputs(sources, &settings),
            level.origin,
            grid.tiles,
        ))
    }

    /// The state of a navmesh whose tiles are in place and nothing has run
    /// yet: no obstacles, no crowd, nothing carved. `origin`: where the
    /// mesh's own zero is (see [`origin`](Self::origin)).
    fn assemble(
        mut mesh: detour::NavMesh,
        settings: NavBakeSettings,
        cache: Option<carve::LayerCache>,
        input_hash: u64,
        origin: Vec3,
        grid: [i32; 2],
    ) -> Self {
        let mut polygons = Vec::new();
        collect_polygon_bounds(&mesh, &mut polygons);
        for poly in &polygons {
            mesh.set_poly_flags(poly.reference, poly.open)
                .expect("a polygon just collected");
        }
        Self {
            mesh,
            settings,
            polygons,
            obstacles: Vec::new(),
            scratch: Vec::new(),
            footprints: Vec::new(),
            filters: Filters::new(),
            links: Links::default(),
            changes: Changes::new(),
            closed: Vec::new(),
            crowd: None,
            crowd_seen: Vec::new(),
            crowd_owners: Vec::new(),
            groups: Groups::default(),
            crowd_stats: NavCrowdStats::default(),
            ground: NEXT_MESH.fetch_add(1, Ordering::Relaxed),
            told_off_mesh: false,
            #[cfg(test)]
            plans: 0,
            input_hash,
            cache,
            carved: Vec::new(),
            carve_failed: false,
            origin,
            offset: -origin,
            grid,
        }
    }

    fn sample_position(&self, point: Vec3, max_distance: f32) -> Option<Vec3> {
        if !point.is_finite() || !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let query = detour::NavMeshQuery::new(&self.mesh, 1).ok()?;
        let (r, p, _) = query
            .find_nearest_poly(&point.to_array(), &[max_distance; 3], &detour::DefaultFilter::default())
            .ok()?;
        let p = Vec3::from_array(p);
        (r != 0 && p.distance(point) <= max_distance).then_some(p)
    }

    fn find_path(&self, from: Vec3, to: Vec3, filter: detour::DefaultFilter) -> Result<Vec<Vec3>, NavPathError> {
        let mut search = Search::new(&self.mesh, &self.settings);
        search.filter = filter;
        let mut corridor = Vec::new();
        let (from, to) = search.corridor(from, to, &mut corridor)?;
        search.corners(from, to, &corridor)
    }

    fn set_obstacles(&mut self, obstacles: &[NavObstacle3D]) {
        if self.obstacles == obstacles {
            return;
        }
        self.obstacles.clear();
        self.obstacles.extend_from_slice(obstacles);
        self.apply_obstacles();
    }
    fn apply_obstacles(&mut self) {
        let radius = self.settings.agent_radius;
        let clearance = self.settings.agent_height;
        // Invalid blocking obstacles fail closed: every polygon is blocked.
        let mut everything = self.carve_failed;
        self.footprints.clear();
        for o in &self.obstacles {
            if o.carve && self.cache.is_some() {
                continue;
            }
            match Footprint::of(o) {
                Some(f) => self.footprints.push(f),
                None => everything = true,
            }
        }
        self.closed.clear();
        if let Some(cache) = &self.cache {
            self.closed.extend(cache.carved_areas());
        }
        for poly in &self.polygons {
            let lo = Vec2::new(poly.min.x, poly.min.z) - radius;
            let hi = Vec2::new(poly.max.x, poly.max.z) + radius;
            let blocked = everything
                || self
                    .footprints
                    .iter()
                    .any(|f| poly.max.y >= f.bottom - clearance && poly.min.y <= f.top && f.overlaps_rect(lo, hi));
            self.mesh
                .set_poly_flags(poly.reference, if blocked { 0 } else { poly.open })
                .expect("cached polygon reference");
            if blocked {
                self.closed.push(Area::polygon(poly.reference, poly.min, poly.max));
            }
        }
        self.changes.set(&mut self.closed);
    }
}

/// A polygon and a point on it, in the mesh's coordinates.
type Place = (detour::PolyRef, [f32; 3]);

/// How far an agent's route leads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Reach {
    /// To its destination, or the ground below it.
    #[default]
    There,
    /// As near as something leads.
    Near,
    /// As far as the search got: plan again from there.
    CutOff,
}

/// Path searches on one mesh. They share the backend's node pool (a third of
/// a megabyte), made for the first one: many agents may plan in one tick.
struct Search<'a> {
    mesh: &'a detour::NavMesh,
    settings: &'a NavBakeSettings,
    /// Where the agent goes that it searches for, and what that costs it. Where
    /// it stands now is wherever it stands.
    filter: detour::DefaultFilter,
    query: Option<detour::NavMeshQuery<'a>>,
}

impl<'a> Search<'a> {
    fn new(mesh: &'a detour::NavMesh, settings: &'a NavBakeSettings) -> Self {
        Self {
            mesh,
            settings,
            filter: detour::DefaultFilter::default(),
            query: None,
        }
    }

    fn query(&mut self) -> Result<&mut detour::NavMeshQuery<'a>, NavPathError> {
        if self.query.is_none() {
            self.query = detour::NavMeshQuery::new(self.mesh, SEARCH_LIMIT).ok();
        }
        self.query.as_mut().ok_or(NavPathError::SearchLimit)
    }

    /// The open surface `p` stands on: within two cells across and a step and
    /// two cells up or down.
    fn on_surface(&mut self, p: Vec3) -> Option<Place> {
        let s = self.settings;
        let ext = [
            s.cell_size * 2.0,
            s.step_height + s.cell_height * 2.0,
            s.cell_size * 2.0,
        ];
        let filter = self.filter.clone();
        let (poly, at, _) = self
            .query()
            .ok()?
            .find_nearest_poly(&p.to_array(), &ext, &filter)
            .ok()?;
        (poly != 0).then_some((poly, at))
    }

    /// The open surface under `p`, however far down: the nearest one, so a
    /// jump on a balcony stays on the balcony. The mesh keeps an agent's
    /// radius from walls and edges, so it may be that far to the side.
    fn below(&mut self, p: Vec3) -> Option<Place> {
        /// Half of how far down to look, in metres.
        const HALF_DEPTH: f32 = 1000.0;
        /// Surfaces above each other at one spot.
        const MOST: usize = 256;
        let s = self.settings;
        let aside = s.agent_radius + s.cell_size * 2.0;
        let up = s.step_height + s.cell_height * 2.0;
        let filter = self.filter.clone();
        let query = self.query().ok()?;
        let mut polys = Vec::new();
        let center = p.with_y(p.y + up - HALF_DEPTH).to_array();
        query
            .query_polygons(&center, &[aside, HALF_DEPTH, aside], &filter, &mut polys, MOST)
            .ok()?;
        let mut best: Option<(f32, Place)> = None;
        for poly in polys {
            let Ok((at, _)) = query.closest_point_on_poly(poly, &p.to_array()) else {
                continue;
            };
            let off = p - Vec3::from_array(at);
            if off.x.abs().max(off.z.abs()) > aside || off.y < -up {
                continue;
            }
            let far = off.length();
            if best.is_none_or(|(least, _)| far < least) {
                best = Some((far, (poly, at)));
            }
        }
        best.map(|(_, place)| place)
    }

    /// The open surface nearest to `p`, wherever it is.
    fn nearest(&mut self, p: Vec3) -> Option<Place> {
        let filter = self.filter.clone();
        let query = self.query().ok()?;
        let mut reach = 2.0;
        while reach < 10_000.0 {
            let (poly, at, _) = query.find_nearest_poly(&p.to_array(), &[reach; 3], &filter).ok()?;
            let far = Vec3::from_array(at).distance(p);
            if poly != 0 && far <= reach {
                return Some((poly, at));
            }
            // One in a corner of the box: a nearer one may be beside it.
            reach = if poly != 0 { far * 1.001 } else { reach * 2.0 };
        }
        None
    }

    /// The polygons from `from` to `to` into `corridor`, and both ends on the
    /// surface. Complete routes only; without one what is in `corridor` means
    /// nothing.
    fn corridor(
        &mut self,
        from: Vec3,
        to: Vec3,
        corridor: &mut Vec<detour::PolyRef>,
    ) -> Result<([f32; 3], [f32; 3]), NavPathError> {
        corridor.clear();
        if !from.is_finite() || !to.is_finite() {
            return Err(NavPathError::NoRoute);
        }
        let a = self.standing(|s| s.on_surface(from)).ok_or(NavPathError::NoRoute)?;
        let b = self.on_surface(to).ok_or(NavPathError::NoRoute)?;
        match self.polygons(a, b, corridor) {
            Some(Reach::There) => Ok((a.1, b.1)),
            Some(Reach::CutOff) => Err(NavPathError::SearchLimit),
            _ => Err(NavPathError::NoRoute),
        }
    }

    /// The polygons from `a` to `b`, and how far they lead. Without a whole
    /// route they end at the one the search came nearest with.
    fn polygons(&mut self, a: Place, b: Place, corridor: &mut Vec<detour::PolyRef>) -> Option<Reach> {
        use detour::Status;
        let filter = self.filter.clone();
        let status = self
            .query()
            .ok()?
            .find_path(a.0, b.0, &a.1, &b.1, &filter, corridor, SEARCH_LIMIT)
            .ok()?;
        Some(if status.has_detail(Status::OUT_OF_NODES | Status::BUFFER_TOO_SMALL) {
            Reach::CutOff
        } else if status.has_detail(Status::PARTIAL_RESULT) || corridor.last() != Some(&b.0) {
            Reach::Near
        } else {
            Reach::There
        })
    }

    /// An agent's way from `from` to `to`: the polygons into `corridor`, both
    /// ends on the surface and how far it leads. A target in the air means the
    /// ground below it; one nothing leads to, the nearest place something
    /// does lead to, or `None` with `stay`.
    fn way(
        &mut self,
        from: Vec3,
        to: Vec3,
        stay: bool,
        corridor: &mut Vec<detour::PolyRef>,
    ) -> Option<([f32; 3], [f32; 3], Reach)> {
        corridor.clear();
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        let a = self.standing(|s| s.on_surface(from).or_else(|| s.below(from)))?;
        let there = self.on_surface(to).or_else(|| self.below(to));
        let b = match there {
            Some(b) => b,
            None if stay => return None,
            None => self.nearest(to)?,
        };
        let reach = self.polygons(a, b, corridor)?;
        if reach == Reach::There {
            let reach = if there.is_some() { reach } else { Reach::Near };
            return Some((a.1, b.1, reach));
        }
        if stay {
            return None;
        }
        // The search knows its polygons by their edges only, which can be
        // metres off: compare the places themselves.
        let aim = there.map_or(to, |b| Vec3::from_array(b.1));
        while corridor.len() > 1 && corridor.last().is_some_and(|&poly| self.is_link(poly)) {
            corridor.pop(); // it ends on the ground
        }
        let filter = self.filter.clone();
        let query = self.query().ok()?;
        let end = |poly| {
            let at = query.closest_point_on_poly(poly, &aim.to_array()).ok()?.0;
            Some((Vec3::from_array(at).distance(aim), (poly, at)))
        };
        let mut best = end(*corridor.last()?)?;
        if reach == Reach::Near {
            // Everything that can be reached has been looked at.
            let mut around = Vec::new();
            query
                .query_polygons(&aim.to_array(), &[best.0; 3], &filter, &mut around, SEARCH_LIMIT)
                .ok()?;
            for poly in around {
                if query.is_in_closed_list(poly)
                    && let Some(other) = end(poly)
                    && other.0 < best.0
                {
                    best = other;
                }
            }
            if corridor.last() != Some(&best.1.0) {
                self.polygons(a, best.1, corridor).filter(|r| *r == Reach::There)?;
            }
        }
        Some((a.1, best.1.1, reach))
    }

    /// The string-pulled corners along `corridor`, from `from` to `to` on it.
    fn corners(
        &mut self,
        from: [f32; 3],
        to: [f32; 3],
        corridor: &[detour::PolyRef],
    ) -> Result<Vec<Vec3>, NavPathError> {
        let mut corners = Vec::new();
        self.query()?
            .find_straight_path(&from, &to, corridor, &mut corners, SEARCH_LIMIT, 0)
            .map_err(|_| NavPathError::NoRoute)?;
        if corners
            .last()
            .is_none_or(|end| end.flags & detour::STRAIGHTPATH_END == 0)
        {
            return Err(NavPathError::SearchLimit);
        }
        Ok(corners.into_iter().map(|p| Vec3::from_array(p.pos)).collect())
    }

    /// Whether nothing of the mesh is under `p` or beside it.
    fn is_off(&mut self, p: Vec3) -> bool {
        self.standing(|s| s.on_surface(p).is_none() && s.below(p).is_none())
    }

    /// Whether a saved path (`path` + `offset`, in the mesh's coordinates)
    /// still leads over `corridor`: a mesh baked from other ground may have
    /// other polygons under the same numbers.
    fn leads_along(&mut self, corridor: &[detour::PolyRef], path: &[Vec3], offset: Vec3) -> bool {
        /// How many points to look at: each is compared with every polygon.
        const SAMPLES: usize = 16;
        if corridor.is_empty() || !changes::is_open(self.mesh, corridor) {
            return false;
        }
        let near = self.settings.cell_size;
        let Ok(query) = self.query() else { return false };
        let samples = path.iter().step_by((path.len() / SAMPLES).max(1)).chain(path.last());
        samples.into_iter().all(|&p| {
            let p = p + offset;
            corridor.iter().any(|&poly| {
                let on = query.closest_point_on_poly(poly, &p.to_array());
                on.is_ok_and(|(q, _)| Vec3::from_array(q).distance(p) <= near)
            })
        })
    }

    /// An agent's [`way`](Self::way) from `from` to `to`, sampled along the
    /// surface.
    // Resolve heights through connected polygons, never a global nearest lookup
    // that could jump between stacked floors. This work happens only on replans.
    fn route(&mut self, from: Vec3, to: Vec3, stay: bool, corridor: &mut Vec<detour::PolyRef>) -> Option<Route> {
        let (start, end, reach) = self.way(from, to, stay, corridor)?;
        // As far as the first link: from its other end it plans on.
        let taken = corridor.iter().position(|&poly| self.is_link(poly));
        let mut link = None;
        let mut beyond = 0.0;
        let corners = match taken {
            Some(i) if i > 0 => {
                let ends = self
                    .mesh
                    .off_mesh_connection_poly_end_points(corridor[i - 1], corridor[i]);
                let (on, off) = ends.ok()?;
                link = Some((corridor[i], Vec3::from(on), Vec3::from(off)));
                beyond = Vec3::from(on).distance(Vec3::from(off));
                if let Ok(rest) = self.corners(off, end, corridor.get(i + 1..)?) {
                    beyond += rest.windows(2).map(|p| p[0].distance(p[1])).sum::<f32>();
                }
                self.corners(start, on, &corridor[..i]).ok()?
            }
            _ => self.corners(start, end, corridor).ok()?,
        };
        let cell = self.settings.cell_size;
        let query = self.query().ok()?;
        // The corridor is chosen already: whatever it leads over.
        let filter = detour::DefaultFilter::default();
        let (mut poly, mut position, _) = query
            .find_nearest_poly(&corners.first()?.to_array(), &[cell; 3], &filter)
            .ok()?;
        if poly == 0 {
            return None;
        }
        let mut route = vec![Vec3::from_array(position)];
        let mut visited = Vec::with_capacity(64);
        for segment in corners.windows(2) {
            let count = (segment[0].distance(segment[1]) / cell).ceil().max(1.0) as usize;
            // Bound route storage for accidental enormous worlds/tiny cells.
            if count > 1_000_000usize.saturating_sub(route.len()) {
                return None;
            }
            for i in 1..=count {
                let target = segment[0].lerp(segment[1], i as f32 / count as f32);
                let (mut next, status) = query
                    .move_along_surface(poly, &position, &target.to_array(), &filter, &mut visited, 64)
                    .ok()?;
                if status.has_detail(detour::Status::BUFFER_TOO_SMALL | detour::Status::OUT_OF_NODES) {
                    return None;
                }
                let on_target = |p: [f32; 3]| (Vec3::from_array(p) - target).with_y(0.0).length() <= cell;
                // Surface moves can land a few ulps outside an edge; closest-point
                // projection handles that boundary and reads detail height safely.
                let moved = visited.last().and_then(|&last| {
                    let p = query.closest_point_on_poly(last, &next).ok()?.0;
                    on_target(p).then_some((last, p))
                });
                (poly, next) = match moved {
                    Some(step) => step,
                    // A target on a seam that the half-open point-in-polygon test
                    // gives to no polygon (such as a tile border whose two edges
                    // are an f32 ulp apart) is never reached: the move reports no
                    // polygon at all, or clamps to the start polygon's nearest
                    // wall, which can be metres away. The target is on the start
                    // polygon's boundary, so step to its projection there: a
                    // straight move inside one convex polygon.
                    None => {
                        let p = query.closest_point_on_poly(poly, &target.to_array()).ok()?.0;
                        if !on_target(p) {
                            return None;
                        }
                        (poly, p)
                    }
                };
                route.push(Vec3::from_array(next));
                position = next;
            }
        }
        Some(Route {
            path: route,
            reach,
            link,
            beyond,
        })
    }

    fn is_link(&self, poly: detour::PolyRef) -> bool {
        self.mesh.runtime_link_id(poly).is_some()
    }

    /// `find` without the agent's rules: it stands where it stands.
    fn standing<T>(&mut self, find: impl FnOnce(&mut Self) -> T) -> T {
        let rules = std::mem::take(&mut self.filter);
        let found = find(self);
        self.filter = rules;
        found
    }
}

/// What a follower walks along.
struct Route {
    path: Vec<Vec3>,
    /// Of the whole way.
    reach: Reach,
    /// The path ends at a link: its polygon, start and end.
    link: Option<(detour::PolyRef, Vec3, Vec3)>,
    /// How far it goes on after the path.
    beyond: f32,
}

/// World-space obstacle component; no Transform3D is needed. A box by default;
/// [`shape`](Self::shape) makes it a cylinder or a convex prism, and
/// [`yaw`](Self::yaw) turns it around world Y.
/// ```
/// use ponko::prelude::*;
/// let obstacle = ponko::d3::NavObstacle::cuboid(Vec3::ZERO, Vec3::splat(2.0));
/// assert_eq!(obstacle.center, Vec3::ZERO);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[non_exhaustive]
pub struct NavObstacle3D {
    /// Center in world space.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavObstacle::cuboid(Vec3::Y, Vec3::splat(2.0)).center, Vec3::Y);
    /// ```
    pub center: Vec3,
    /// Its whole size along its own X, Y, Z, as a box collider's (world axes
    /// until [`yaw`](Self::yaw) turns it); not negative. See [`NavObstacleShape`] for what
    /// each shape uses.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavObstacle::cuboid(Vec3::ZERO, Vec3::ONE).size, Vec3::ONE);
    /// ```
    pub size: Vec3,
    /// Turn around world Y in radians, as `Quat::from_rotation_y(yaw)` turns
    /// a model: positive turns +X toward -Z. Default 0.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut crate_box = ponko::d3::NavObstacle::cuboid(Vec3::ZERO, vec3(2.0, 1.0, 0.5));
    /// crate_box.yaw = std::f32::consts::FRAC_PI_4;
    /// ```
    #[serde(default)]
    pub yaw: f32,
    /// The footprint: a box (the default), a cylinder or a convex polygon.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavObstacle::cuboid(Vec3::ZERO, Vec3::splat(2.0)).shape, ponko::d3::NavObstacleShape::Box);
    /// ```
    #[serde(default)]
    pub shape: NavObstacleShape,
    /// Rebuild cached heightfield layers to cut a real hole of the exact
    /// shape. Default false. Needs a mesh baked with `NavBakeSettings::carving`;
    /// otherwise this blocks like any other obstacle.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(!ponko::d3::NavObstacle::cuboid(Vec3::ZERO, Vec3::splat(2.0)).carve);
    /// ```
    #[serde(default)]
    pub carve: bool,
}
impl NavObstacle3D {
    /// This obstacle `by` further along (to a nav mesh's own coordinates).
    fn moved(mut self, by: Vec3) -> Self {
        self.center += by;
        self
    }
    /// The world origin moved by `delta` (`origin::shift`).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        self.center -= delta;
    }
    /// Creates an unturned box of this `size` around `center`, as
    /// [`Collider::cuboid`](crate::d3::Collider::cuboid)'s. Invalid values
    /// block the entire mesh.
    /// ```
    /// # use ponko::prelude::*;
    /// let obstacle = ponko::d3::NavObstacle::cuboid(Vec3::Y, Vec3::splat(2.0));
    /// assert_eq!(obstacle.size.y, 2.0);
    /// ```
    #[must_use]
    pub fn cuboid(center: Vec3, size: Vec3) -> Self {
        Self {
            center,
            size,
            yaw: 0.0,
            shape: NavObstacleShape::Box,
            carve: false,
        }
    }
    /// Creates an upright cylinder, `height` tall, around `center`.
    /// ```
    /// # use ponko::prelude::*;
    /// let pillar = ponko::d3::NavObstacle::cylinder(vec3(0.0, 1.0, 0.0), 2.0, 0.5);
    /// assert_eq!(pillar.size, vec3(1.0, 2.0, 1.0));
    /// ```
    #[must_use]
    pub fn cylinder(center: Vec3, height: f32, radius: f32) -> Self {
        Self {
            shape: NavObstacleShape::Cylinder,
            ..Self::cuboid(center, Vec3::new(2.0 * radius, height, 2.0 * radius))
        }
    }
    /// Creates an upright prism over a convex polygon of `(x, z)` offsets
    /// from `center`, `height` tall. `None` when the points
    /// are not a convex polygon (see [`NavConvexPolygon::new`]).
    /// `size.x` and `.z` are set to the polygon's bounds; the
    /// polygon alone decides the footprint.
    /// ```
    /// # use ponko::prelude::*;
    /// let ramp = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(0.0, 1.0)];
    /// let wedge = ponko::d3::NavObstacle::convex(vec3(0.0, 1.0, 0.0), &ramp, 2.0).unwrap();
    /// assert_eq!(wedge.size, Vec3::splat(2.0));
    /// ```
    #[must_use]
    pub fn convex(center: Vec3, points: &[Vec2], height: f32) -> Option<Self> {
        let polygon = NavConvexPolygon::new(points)?;
        let reach = points.iter().fold(Vec2::ZERO, |m, p| m.max(p.abs()));
        Some(Self {
            shape: NavObstacleShape::Convex(polygon),
            ..Self::cuboid(center, Vec3::new(2.0 * reach.x, height, 2.0 * reach.y))
        })
    }
}

/// Agent component; its feet follow the surface, without gravity.
/// Enable `avoidance` to use DetourCrowd instead of the original path follower.
/// The original follower retains path storage and allocates only on replans.
/// Crowd mode retains slots/corridors but the backend allocates query scratch.
///
/// Build one with struct-update syntax, like any other component. A literal
/// always ends with `..Default::default()` (the [`state`](Self::state) field
/// has no public constructor), so new settings can arrive without breaking it.
/// ```
/// use ponko::prelude::*;
/// let agent = ponko::d3::NavAgent {
///     speed: 4.0,
///     destination: Some(Vec3::X * 4.0),
///     ..Default::default()
/// };
/// assert_eq!(agent.radius, 0.3);
/// ```
#[derive(Clone, Debug, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct NavAgent3D {
    /// Maximum speed in world units per second. Nonpositive/nonfinite stops.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::d3::NavAgent::default().speed > 0.0);
    /// ```
    #[field(unit = "m/s", limit = 0.0..)]
    pub speed: f32,
    /// Agent radius, no larger than the bake radius. Defaults to 0.3.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavAgent::default().radius, 0.3);
    /// ```
    #[field(unit = "m", limit = 0.0..)]
    pub radius: f32,
    /// Maximum acceleration per second. The original follower turns without inertia.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::d3::NavAgent::default().acceleration > 0.0);
    /// ```
    #[field(unit = "m/s²", limit = 0.0..)]
    pub acceleration: f32,
    /// Requested feet position. Changing it plans a new route and keeps the
    /// speed, so it may follow a moving target every tick. None stops desired
    /// motion (crowd overlap correction may still displace a stopped agent).
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::d3::NavAgent::default().destination.is_none());
    /// ```
    ///
    /// A target in the air, such as a player who jumps, means the ground below
    /// it. When nothing leads there, the agent goes as near as it can and
    /// says so ([`NavAgentStatus::AsNearAsPossible`]).
    pub destination: Option<Vec3>,
    /// Stand still, with the status [`NoRoute`](NavAgentStatus::NoRoute), when
    /// nothing leads to the destination, instead of going as near as possible.
    /// Default false.
    pub stay_if_unreachable: bool,
    /// Where it goes and what that costs it, if that differs from the others:
    /// a duck swims, a tank climbs no ladder. See [`NavRules`].
    #[serde(skip_serializing_if = "NavRules::is_default")]
    pub rules: NavRules,
    /// Walk around other agents instead of through them (DetourCrowd). On by
    /// default. Agents that stand still are walked around too; agents without
    /// it, or with a `radius` of 0, are ignored by the others and cost less,
    /// such as the only one in a level or a rat among many.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::d3::NavAgent::default().avoidance);
    /// ```
    pub avoidance: bool,
    /// Nonnegative separation steering weight (not a right-of-way priority).
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavAgent::default().avoidance_weight, 2.0);
    /// ```
    #[field(limit = 0.0..)]
    pub avoidance_weight: f32,
    /// Neighbour and wall query distance, in world units; must be positive.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::NavAgent::default().neighbour_distance, 3.6);
    /// ```
    #[field(unit = "m", limit = 0.0..)]
    pub neighbour_distance: f32,
    /// Progress kept by [`step_navmesh3d`]: the current path, the crowd slot
    /// and the speed reached. Opaque; fill it with `..Default::default()`.
    /// Copying it along with a clone is fine: the step notices it belongs to
    /// another entity and plans again. A save holds the path, so an agent
    /// walks on along it after a load, unless the mesh there is another now.
    /// ```
    /// # use ponko::prelude::*;
    /// let walker = ponko::d3::NavAgent { speed: 2.0, ..Default::default() };
    /// let runner = ponko::d3::NavAgent { speed: 6.0, ..walker.clone() };
    /// assert_eq!(runner.radius, walker.radius);
    /// ```
    #[field(read_only)]
    #[serde(skip_serializing_if = "NavAgentState::is_new")]
    pub state: NavAgentState,
}
impl Default for NavAgent3D {
    fn default() -> Self {
        Self {
            speed: 3.0,
            radius: 0.3,
            acceleration: 10.0,
            destination: None,
            rules: NavRules::default(),
            stay_if_unreachable: false,
            avoidance: true,
            avoidance_weight: 2.0,
            neighbour_distance: 3.6,
            state: NavAgentState::new(),
        }
    }
}

/// The opaque progress of a [`NavAgent`](NavAgent3D), in its
/// [`state`](NavAgent3D::state) field. It has no public constructor, so a
/// `NavAgent` literal always ends with `..Default::default()` (or
/// `..other_agent`).
/// ```
/// # use ponko::prelude::*;
/// let agent = ponko::d3::NavAgent::default();
/// let _progress: &ponko::d3::NavAgentState = &agent.state;
/// ```
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(into = "Progress", from = "Progress")]
pub struct NavAgentState {
    crowd_id: Option<AgentHandle>,
    /// Where the crowd had the agent, in the mesh's coordinates: a slot that
    /// is elsewhere (the world was rolled back) isn't this agent's any more.
    crowd_position: Vec3,
    path: Vec<Vec3>,
    /// The polygons `path` leads through.
    corridor: Vec<detour::PolyRef>,
    corner: usize,
    /// How far along `path` is left, in metres.
    remaining: f32,
    /// Where the route ends.
    reach: Reach,
    /// What was closed when the route was planned or last found unaffected.
    /// `None`: plan before moving.
    layout: Option<Arc<Layout>>,
    planned_destination: Option<Vec3>,
    /// The agent's rules then.
    planned_rules: NavRules,
    expected_position: Vec3,
    /// The speed reached, in m/s. A replan keeps it; a teleport loses it.
    speed: f32,
    /// How the last step moved the agent, in m/s.
    velocity: Vec3,
    status: NavAgentStatus,
    /// The order it follows, from `Ctx::order_move`.
    order: Option<Part>,
    /// The link at the end of `path`.
    then: Option<Crossing>,
    /// The link it is on.
    crossing: Option<Crossing>,
    /// It comes from a save and hasn't been looked at since.
    loaded: bool,
    /// The game was told in this run that it has no mesh to walk on.
    told_no_mesh: bool,
}

/// What a save holds of a [`NavAgentState`]: not the crowd's slot nor the
/// layout, which are of this run.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Progress {
    destination: Option<Vec3>,
    #[serde(skip_serializing_if = "NavRules::is_default")]
    rules: NavRules,
    /// Where the last step left the agent.
    position: Option<Vec3>,
    /// The rest of the path; its end stays when the agent is there.
    path: Vec<Vec3>,
    at_the_end: bool,
    polygons: Vec<detour::PolyRef>,
    remaining: f32,
    reach: Reach,
    speed: f32,
    velocity: Vec3,
    status: NavAgentStatus,
    order: Option<Part>,
    then: Option<Crossing>,
    crossing: Option<Crossing>,
}

impl From<NavAgentState> for Progress {
    fn from(mut s: NavAgentState) -> Self {
        let at_the_end = s.corner >= s.path.len();
        s.path.drain(..s.corner.min(s.path.len().saturating_sub(1)));
        Self {
            destination: s.planned_destination,
            rules: s.planned_rules,
            position: s.expected_position.is_finite().then_some(s.expected_position),
            at_the_end,
            path: s.path,
            polygons: s.corridor,
            remaining: s.remaining,
            reach: s.reach,
            speed: s.speed,
            velocity: s.velocity,
            status: s.status,
            order: s.order,
            then: s.then,
            crossing: s.crossing,
        }
    }
}

impl From<Progress> for NavAgentState {
    fn from(p: Progress) -> Self {
        Self {
            corner: if p.at_the_end { p.path.len() } else { 0 },
            path: p.path,
            corridor: p.polygons,
            remaining: p.remaining,
            reach: p.reach,
            planned_destination: p.destination,
            planned_rules: p.rules,
            expected_position: p.position.unwrap_or(Vec3::NAN),
            speed: p.speed,
            velocity: p.velocity,
            status: p.status,
            order: p.order,
            then: p.then,
            crossing: p.crossing,
            loaded: true,
            ..Self::new()
        }
    }
}

/// How a [`NavAgent`](NavAgent3D) is getting on, from
/// [`NavAgent::status`](NavAgent3D::status).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NavAgentStatus {
    /// It has no destination (or no navigation step has run yet).
    #[default]
    Idle,
    /// It has a destination, but the world has no [`NavMesh`](NavMesh3D) to
    /// walk on. Bake one, also after loading a save: a save doesn't hold it.
    NoNavMesh,
    /// On its way.
    Moving,
    /// On its way, on a [`NavLink`]: it jumps, climbs, or waits for its door.
    /// [`NavAgent::crossing`](NavAgent3D::crossing) says which.
    Crossing,
    /// At its destination, or on the ground below it. With
    /// [`avoidance`](NavAgent3D::avoidance), within its radius of it: agents
    /// that share a destination can't all get there.
    Arrived,
    /// It stands still as near to its destination as it can get: nothing leads
    /// there, such as onto a table or into a closed room. It walks on when
    /// something opens. With
    /// [`stay_if_unreachable`](NavAgent3D::stay_if_unreachable) it is
    /// [`NoRoute`](Self::NoRoute) instead.
    AsNearAsPossible,
    /// It stands still where it was: nothing leads to its destination and it
    /// has [`stay_if_unreachable`](NavAgent3D::stay_if_unreachable), or it
    /// isn't above an open part of the mesh itself. It walks on when
    /// something opens. [`NavMesh::find_path`](NavMesh3D::find_path) says
    /// whether the search gave up instead ([`NavPathError::SearchLimit`]).
    NoRoute,
    /// It stands still: its settings can't move it, such as a
    /// [`radius`](NavAgent3D::radius) larger than the bake's, a
    /// [`speed`](NavAgent3D::speed) of 0 or a destination that isn't finite.
    InvalidSettings,
}

impl NavAgent3D {
    /// Whether it is walking, has arrived or can't get there, as of the last
    /// [`step_navmesh3d`]: a destination set since then isn't in it yet.
    /// ```
    /// use ponko::d3::{NavAgent, NavAgentStatus, NavMesh, Transform};
    /// use ponko::prelude::*;
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), Transform::default());
    /// let mut world = Game::new("guard", 1, 1).run_headless_with(120, |ctx| {
    ///     ctx.world.insert_resource(NavMesh::bake(&[floor], Default::default()).unwrap());
    ///     let guard = NavAgent { destination: Some(Vec3::X * 2.0), avoidance: false, ..Default::default() };
    ///     ctx.world.spawn((Transform::default(), guard));
    /// });
    /// let mut guards = world.query::<&NavAgent>();
    /// let guard = guards.iter().next().unwrap();
    /// assert_eq!(guard.status(), NavAgentStatus::Arrived);
    /// assert_eq!((guard.velocity(), guard.remaining_distance()), (Vec3::ZERO, 0.0));
    /// ```
    #[must_use]
    pub fn status(&self) -> NavAgentStatus {
        self.state.status
    }
    /// How fast it goes and where to, in metres per second, as of the last
    /// [`step_navmesh3d`]: its length is the speed for a walk animation.
    #[must_use]
    pub fn velocity(&self) -> Vec3 {
        self.state.velocity
    }
    /// How far it has left to go along its route, in metres, as of the last
    /// [`step_navmesh3d`]; 0 without a route. With
    /// [`avoidance`](Self::avoidance) it goes along the next four corners and
    /// straight on from there: exact near the end, a little short before.
    #[must_use]
    pub fn remaining_distance(&self) -> f32 {
        self.state.remaining
    }
    /// The world origin moved by `delta` (`origin::shift`): the destination
    /// and the progress along the path move with the agent's transform, so
    /// it walks on without planning again.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        if let Some(d) = &mut self.destination {
            *d -= delta;
        }
        let s = &mut self.state;
        if let Some(d) = &mut s.planned_destination {
            *d -= delta;
        }
        for p in &mut s.path {
            *p -= delta;
        }
        s.expected_position -= delta;
        if let Some(order) = &mut s.order {
            order.shift_origin(delta);
        }
        for crossing in [&mut s.then, &mut s.crossing].into_iter().flatten() {
            crossing.shift_origin(delta);
        }
    }
}

impl NavAgentState {
    fn new() -> Self {
        Self {
            crowd_id: None,
            crowd_position: Vec3::NAN,
            path: Vec::new(),
            corridor: Vec::new(),
            corner: 0,
            remaining: 0.0,
            reach: Reach::There,
            layout: None,
            planned_destination: None,
            planned_rules: NavRules::default(),
            expected_position: Vec3::NAN,
            speed: 0.0,
            velocity: Vec3::ZERO,
            status: NavAgentStatus::Idle,
            order: None,
            then: None,
            crossing: None,
            loaded: false,
            told_no_mesh: false,
        }
    }
    /// No step has seen it yet: nothing to save.
    fn is_new(&self) -> bool {
        self.planned_destination.is_none()
            && self.expected_position.is_nan()
            && self.status == NavAgentStatus::Idle
            && self.order.is_none()
    }
    /// What it means to have come to the end of the route. One that was cut
    /// off is planned on from here in the next step.
    fn at_the_end(&mut self) -> NavAgentStatus {
        match self.reach {
            Reach::There => NavAgentStatus::Arrived,
            Reach::Near => NavAgentStatus::AsNearAsPossible,
            Reach::CutOff => {
                self.planned_destination = None;
                NavAgentStatus::Moving
            }
        }
    }
    /// Standing still, with no route: the next destination is planned afresh.
    fn stop(&mut self, status: NavAgentStatus) {
        self.status = status;
        self.velocity = Vec3::ZERO;
        self.speed = 0.0;
        self.remaining = 0.0;
        self.layout = None;
    }
}

/// Moves the navigation agents. The game runs it every tick at the end of
/// [`Phase::AfterPhysics`](crate::game::Phase::AfterPhysics)
/// ([`Systems::STEP_NAVMESH3D`](crate::game::Systems::STEP_NAVMESH3D)), so a
/// destination set by a simulation system counts in the same tick. Add it
/// where you want it instead, or call it from a system of yours in every
/// tick, and the game doesn't run its own. The game's own step holds while
/// the 3D physics is paused (`ctx.physics3d.pause()`).
///
/// Without a [`NavMesh`](NavMesh3D) resource the agents stand still, with the
/// status [`NoNavMesh`](NavAgentStatus::NoNavMesh), and a warning says so once.
/// Each tick gathers the obstacle components, plans
/// for the agents that need it, then moves them all. An agent plans when its
/// destination changes, after a teleport or a new mesh, and when an obstacle
/// closed its route or opened what may be a shorter one; it keeps its speed.
/// Agents with no route retry when something opens. No window/GPU is required.
/// ```
/// use ponko::prelude::*;
/// Game::new("server", 1, 1).run_headless_with(1, |ctx| {
///     let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
///     ctx.world.insert_resource(ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap());
///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::NavAgent::default()));
/// });
/// ```
pub fn step_navmesh3d(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    step_world(&mut ctx.world, dt);
    if let Some(nav) = ctx.world.get_resource_mut::<NavMesh3D>() {
        nav.stepped = true;
    }
}

/// The engine's own step: not in a tick in which one of the game's systems
/// called [`step_navmesh3d`], and not while the 3D physics is paused.
pub(crate) fn step_unless_the_game_did(ctx: &mut Ctx) {
    #[cfg(feature = "physics3d")]
    let held = ctx.physics3d.is_paused();
    #[cfg(not(feature = "physics3d"))]
    let held = false;
    let stepped = match ctx.world.get_resource_mut::<NavMesh3D>() {
        Some(nav) => std::mem::take(&mut nav.stepped),
        None => false,
    };
    if !stepped && !held {
        let dt = ctx.time.dt();
        step_world(&mut ctx.world, dt);
    }
}

/// What [`step_navmesh3d`] uses, as a declaration: it writes the
/// [`NavMesh3D`] resource (obstacles, carving and the crowd live in it),
/// reads the timestep ([`Service::Time`](crate::access::Service::Time)),
/// reads [`NavObstacle3D`] and [`NavLink`], and writes [`d3::Transform`](crate::d3::Transform) and
/// [`NavAgent3D`].
/// Nothing else: no events, commands, physics or drawing.
///
/// Add the step with it to have
/// [`Game::access_report`](crate::game::Game::access_report) list what it touches
/// and debug builds check that it stays inside it. The step keeps `&mut Ctx`
/// and its place in the order; see [`access`](crate::access).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::systems;
///
/// let game = Game::new("server", 1, 1).add(
///     Phase::AfterPhysics,
///     systems::step_navmesh3d.access(systems::step_navmesh3d_access()),
/// );
/// # let _ = game;
/// ```
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_navmesh3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Time)
        .write_resource::<NavMesh3D>()
        .read::<NavObstacle3D>()
        .read::<NavLink>()
        .write::<Transform3D>()
        .write::<NavAgent3D>()
}

/// [`step_navmesh3d`] without a `Ctx`: the [`NavMesh3D`] resource, the agent
/// and obstacle components, and the timestep are all it uses.
///
/// The baked state moves out of the resource for the step, so [`step`] can
/// borrow it alongside the world's agent queries, and goes back right after.
/// While it is out the resource reads as empty, but nothing else runs then:
/// `step` doesn't touch resources.
fn step_world(world: &mut World, dt: f32) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }
    let Some(mut nav) = world.get_resource_mut::<NavMesh3D>().and_then(|nav| nav.state.take()) else {
        stand_without_a_mesh(world);
        return;
    };
    step(&mut nav, world, dt);
    let kept = world.resource_mut::<NavMesh3D>();
    kept.state = Some(nav);
}

/// Agents that are sent somewhere and have no mesh to walk on say so with
/// their status, and the first of them with a warning. What they know of their
/// way stays, for a mesh baked after loading a save.
fn stand_without_a_mesh(world: &mut World) {
    let without = |a: &NavAgent3D| match (a.destination, a.state.status) {
        (Some(_), _) => (NavAgentStatus::NoNavMesh, true),
        (None, NavAgentStatus::NoNavMesh) => (NavAgentStatus::Idle, a.state.told_no_mesh),
        (None, status) => (status, a.state.told_no_mesh),
    };
    let (mut waiting, mut known, mut changed) = (0, false, false);
    world.query::<&NavAgent3D>().for_each(|a| {
        waiting += usize::from(a.destination.is_some());
        known |= a.state.told_no_mesh;
        changed |= without(a) != (a.state.status, a.state.told_no_mesh);
    });
    if !changed {
        return;
    }
    world.query::<&mut NavAgent3D>().for_each(|a| {
        (a.state.status, a.state.told_no_mesh) = without(a);
        a.state.velocity = Vec3::ZERO;
    });
    if waiting > 0 && !known {
        let who = if waiting == 1 {
            "a NavAgent has a destination".to_string()
        } else {
            format!("{waiting} NavAgents have a destination")
        };
        ponko_base::say!(
            Warn,
            "{who}, but there is no NavMesh to walk on: bake one with NavMesh::bake_level and \
             ctx.world.insert_resource it, also after loading a save"
        );
    }
}

/// Says once for each mesh that an agent sent somewhere isn't on it.
fn say_off_the_mesh(told: &mut bool, entity: Entity, at: Vec3) {
    if !std::mem::replace(told, true) {
        ponko_base::say!(
            Warn,
            "a NavAgent (entity {entity:?}) has a destination, but there is no navmesh below it at {at}: it \
             stands still until it is on one. DebugView::NavMesh shows the mesh; bake it after the level is spawned"
        );
    }
}

/// One navigation tick on explicit inputs: the baked state, the world whose
/// [`NavObstacle3D`] it reads and whose [`d3::Transform`](crate::d3::Transform) / [`NavAgent3D`] it
/// moves, and a positive, finite timestep.
fn step(nav: &mut NavState, world: &mut World, dt: f32) {
    nav.scratch.clear();
    let o = nav.offset;
    world
        .query::<&NavObstacle3D>()
        .for_each(|ob| nav.scratch.push(ob.moved(o)));
    if nav.scratch != nav.obstacles {
        let obstacles = std::mem::take(&mut nav.scratch);
        nav.set_obstacles(&obstacles);
        nav.scratch = obstacles;
    }
    match nav.update_carving(1) {
        // Links may have lost the ground under them, or found some.
        Ok(rebuilt) if rebuilt > 0 => nav.note_links(),
        Ok(_) => {}
        Err(_) => {
            nav.carve_failed = true;
            nav.apply_obstacles();
        }
    }
    nav.links.scratch.clear();
    world.query::<(Entity, &NavLink)>().for_each(|(entity, link)| {
        let mut link = *link;
        link.shift_origin(-o);
        nav.links
            .scratch
            .push(link::Kept::new(entity.index(), Some(entity), link));
    });
    nav.sync_links();
    nav.filters.make_room();
    link::step(world, &nav.links, o, dt);
    order::step(world, &mut nav.groups, dt);
    step_crowd(world, nav, dt);
    follow_paths(world, nav, dt);
}

/// Stops an agent whose settings can't move it. One that was sent somewhere
/// would stand there without a word, so the first time this says why.
#[cold]
fn refuse(a: &mut NavAgent3D, baked_for: f32) {
    if a.state.status != NavAgentStatus::InvalidSettings
        && let Some(to) = a.destination
    {
        let why = if a.radius > baked_for {
            format!(
                "its radius {} is larger than the {baked_for} the navmesh was baked for: bake with \
                 NavBakeSettings::with_agent_radius({0}), or make the agent smaller",
                a.radius
            )
        } else {
            format!(
                "its settings or its position aren't usable numbers (radius {}, speed {}, acceleration {})",
                a.radius, a.speed, a.acceleration
            )
        };
        ponko_base::say!(Warn, "a NavAgent sent to {to} stands still: {why}");
    }
    a.state.stop(NavAgentStatus::InvalidSettings);
}

/// Moves the agents without avoidance along their paths, planning first for
/// those whose destination changed or whose route a change can affect.
fn follow_paths(world: &mut World, nav: &mut NavState, dt: f32) {
    let o = nav.offset;
    let changes = &mut nav.changes;
    let mut search = Search::new(&nav.mesh, &nav.settings);
    let mut agents = world.query::<(Entity, &mut Transform3D, &mut NavAgent3D)>();
    agents.for_each(|(entity, t, a)| {
        if a.avoids() || a.state.crossing.is_some() {
            return;
        }
        if a.state.crowd_id.take().is_some() {
            // Avoidance was just turned off: the crowd had the route.
            a.state.layout = None;
        }
        let valid = a.radius.is_finite()
            && a.radius >= 0.0
            && a.radius <= nav.settings.agent_radius
            && a.speed.is_finite()
            && a.speed > 0.0
            && a.acceleration.is_finite()
            && a.acceleration > 0.0
            && t.position.is_finite();
        if !valid || a.destination.is_some_and(|d| !d.is_finite()) {
            refuse(a, nav.settings.agent_radius);
            return;
        }
        let Some(destination) = a.destination else {
            a.state.stop(NavAgentStatus::Idle);
            return;
        };
        let part = a.part().copied();
        if let Some(part) = part.filter(|part| part.settled) {
            a.state.stop(order::status(&part));
            a.state.expected_position = t.position;
            return;
        }
        let waits = part.is_some_and(|part| part.waits > 0);
        let speed = part.map_or(a.speed, |part| part.speed(a.speed));
        let filter = nav.filters.index(&a.rules);
        let s = &mut a.state;
        if t.position != s.expected_position {
            // Teleported, or a copy of another agent: from a standstill.
            s.speed = 0.0;
            s.layout = None;
        } else if s.loaded && search.leads_along(&s.corridor, &s.path[s.corner.min(s.path.len())..], o) {
            // From a save, on the mesh it was planned on.
            s.layout = Some(changes.now().clone());
        }
        s.loaded = false;
        if !waits
            && (s.planned_destination != Some(destination)
                || s.planned_rules != a.rules
                || (!changes.is_now(s.layout.as_ref())
                    && path_affected(
                        s,
                        changes,
                        &nav.mesh,
                        nav.filters.get(filter),
                        t.position + o,
                        destination + o,
                    )))
        {
            #[cfg(test)]
            {
                nav.plans += 1;
            }
            s.path.clear();
            s.corner = 0;
            s.remaining = 0.0;
            s.then = None;
            let stay = a.stay_if_unreachable;
            search.filter.clone_from(nav.filters.get(filter));
            if let Some(route) = search.route(t.position + o, destination + o, stay, &mut s.corridor) {
                s.reach = route.reach;
                s.path.extend(route.path.into_iter().map(|p| p - o));
                s.then = route
                    .link
                    .and_then(|(poly, from, to)| nav.links.crossing(&nav.mesh, poly, from, to, o));
                s.remaining = route.beyond;
                let mut last = t.position;
                for &p in &s.path {
                    s.remaining += last.distance(p);
                    last = p;
                }
                if s.reach == Reach::CutOff && s.remaining <= nav.settings.cell_size {
                    // It planned on from where the last search gave up, and
                    // came no further.
                    s.reach = Reach::Near;
                }
            } else {
                s.corridor.clear();
                if !nav.told_off_mesh && search.is_off(t.position + o) {
                    say_off_the_mesh(&mut nav.told_off_mesh, entity, t.position);
                }
            }
            s.planned_destination = Some(destination);
            s.planned_rules = a.rules;
        }
        if !changes.is_now(s.layout.as_ref()) {
            s.layout = Some(changes.now().clone());
        }
        let start = t.position;
        s.speed = (s.speed + a.acceleration * dt).min(speed);
        let reach = s.speed * dt;
        let mut left = reach;
        while let Some(&target) = s.path.get(s.corner) {
            let delta = target - t.position;
            let distance = delta.length();
            if distance <= left {
                t.position = target;
                left -= distance;
                s.corner += 1;
            } else {
                t.position += delta / distance * left;
                left = 0.0;
                break;
            }
        }
        if s.corner == s.path.len()
            && let Some(link) = s.then.take()
        {
            s.crossing = Some(link.begin(t.position, speed));
            s.status = NavAgentStatus::Crossing;
        } else if s.corner == s.path.len() {
            // The end: only as fast as the way there took, so an agent that
            // keeps up with a moving target doesn't start over every tick.
            s.speed = (reach - left) / dt;
            s.remaining = 0.0;
            s.status = if waits {
                NavAgentStatus::Moving
            } else if s.path.is_empty() {
                NavAgentStatus::NoRoute
            } else {
                s.at_the_end()
            };
        } else {
            s.remaining = (s.remaining - reach).max(0.0);
            s.status = NavAgentStatus::Moving;
        }
        s.velocity = (t.position - start) / dt;
        s.expected_position = t.position;
    });
}

/// Whether what closed or opened since the agent planned can affect its route
/// (`from` and `to` in the mesh's coordinates).
fn path_affected(
    s: &NavAgentState,
    changes: &mut Changes,
    mesh: &detour::NavMesh,
    filter: &detour::DefaultFilter,
    from: Vec3,
    to: Vec3,
) -> bool {
    let Some(opened) = s.layout.as_ref().and_then(|seen| changes.opened_since(seen)) else {
        return true;
    };
    if s.path.is_empty() {
        // No way there: anything that opened may be one.
        return !opened.is_empty();
    }
    if !changes::is_open(mesh, &s.corridor) {
        return true;
    }
    if s.reach != Reach::There || !is_plain(filter) {
        // It ends short of the destination: a way there may be a long one. Or
        // a longer way may be the better one.
        return !opened.is_empty();
    }
    // The path ends at the closest open point; one closer to the destination
    // may have opened.
    let end = s.path[s.path.len() - 1] - s.expected_position + from;
    let length = s.remaining + end.with_y(0.0).distance(to.with_y(0.0));
    opened.iter().any(|area| area.could_shorten(from, to, length))
}

/// Whether what closed or opened since the crowd agent planned can affect its
/// way to `destination`, or the walls it keeps from.
fn crowd_affected(
    a: &NavAgent3D,
    agent: &crowd::CrowdAgent,
    changes: &mut Changes,
    mesh: &detour::NavMesh,
    filter: &detour::DefaultFilter,
    destination: Vec3,
) -> bool {
    let Some(opened) = a.state.layout.as_ref().and_then(|seen| changes.opened_since(seen)) else {
        return true;
    };
    if matches!(
        agent.target_state,
        crowd::TargetState::None | crowd::TargetState::Failed
    ) {
        return !opened.is_empty();
    }
    let corridor = agent.corridor.path();
    if corridor.last() != Some(&agent.target_ref) || !changes::is_open(mesh, corridor) {
        return true;
    }
    if opened.is_empty() {
        return false;
    }
    if a.state.reach != Reach::There || !is_plain(filter) {
        return true;
    }
    let from = Vec3::from_array(agent.npos);
    // The crowd remembers the walls around each agent until it has walked on
    // a quarter of their range: one that is gone would still hold it back.
    if opened
        .iter()
        .any(|area| area.distance(from) <= a.neighbour_distance * 1.25)
    {
        return true;
    }
    let mut corners = Vec::new();
    let straight = detour::NavMeshQuery::new(mesh, 1).and_then(|q| {
        q.find_straight_path(
            &agent.npos,
            &agent.target_pos,
            corridor,
            &mut corners,
            corridor.len() + 2,
            0,
        )
    });
    if straight.is_err() {
        return true;
    }
    let (mut last, mut length) = (from, 0.0);
    for corner in &corners {
        let p = Vec3::from_array(corner.pos);
        length += last.distance(p);
        last = p;
    }
    length += last.with_y(0.0).distance(destination.with_y(0.0));
    opened.iter().any(|area| area.could_shorten(from, destination, length))
}

/// How far a crowd agent has left to go, along its next corners and straight
/// on from the last of them, and what that says about it.
fn crowd_progress(a: &mut NavAgent3D, agent: &crowd::CrowdAgent) -> (NavAgentStatus, f32) {
    if a.destination.is_none() {
        return (NavAgentStatus::Idle, 0.0);
    }
    if let Some(part) = a.part() {
        if part.settled {
            return (order::status(part), 0.0);
        }
        if part.waits > 0 {
            let left = part.place.distance(a.state.expected_position);
            return (NavAgentStatus::Moving, left);
        }
    }
    if matches!(
        agent.target_state,
        crowd::TargetState::None | crowd::TargetState::Failed
    ) || agent.state == crowd::AgentState::Invalid
    {
        return (NavAgentStatus::NoRoute, 0.0);
    }
    let mut last = a.state.crowd_position;
    let mut left = 0.0;
    let corners = agent.corners.iter().map(|corner| corner.pos);
    for p in corners.chain([agent.target_pos]).map(Vec3::from_array) {
        left += last.distance(p);
        last = p;
    }
    // The crowd slows its agents down before the end and never quite stops them.
    if left <= a.radius {
        (a.state.at_the_end(), left)
    } else {
        (NavAgentStatus::Moving, left)
    }
}

/// More than any search takes.
const WHOLE_SEARCHES: usize = u32::MAX as usize;

/// An acceleration that reaches any speed in one step.
const AT_ONCE: f32 = 1.0e6;

// Persistent slots preserve velocity/corridors; the crowd is only made again when
// a tick takes another time. No entity-index scan per neighbour.
fn step_crowd(world: &mut World, nav: &mut NavState, dt: f32) {
    if nav.crowd.is_none() && !world.query::<&NavAgent3D>().iter().any(NavAgent3D::avoids) {
        return;
    }
    // Bound simulation steps for collision prediction during low-rate ticks.
    let steps = (dt / (1.0 / 60.0)).ceil().clamp(1.0, 64.0) as u32;
    let step = dt / steps as f32;
    if nav.crowd.as_ref().is_none_or(|c| c.params().fixed_dt != step) {
        let mut p = CrowdWorldParams::default();
        p.max_agents = MAX_WORLD_AGENTS;
        p.max_heavy_agents = MAX_WORLD_AGENTS;
        p.max_radius = (nav.settings.agent_radius * 1.3).max(0.001);
        p.fixed_dt = step;
        // Up to eight searches a step, and none goes on into the next: one that
        // did would fail or not by what had changed on the mesh meanwhile, which
        // a rollback can't bring back.
        p.path_queue.iterations = WHOLE_SEARCHES;
        nav.crowd = CrowdWorld::new(&nav.mesh, &p, Limits::default()).ok();
        if let Some(c) = &mut nav.crowd {
            c.set_fixes(navmesh_rs::UpstreamFixes::ALL);
        }
        nav.filters.new_crowd();
        nav.crowd_owners.clear();
    }
    let Some(c) = &mut nav.crowd else {
        return;
    };
    let o = nav.offset;
    let changes = &mut nav.changes;
    let mut search = Search::new(&nav.mesh, &nav.settings);
    let mut corridor = Vec::new();
    nav.crowd_seen.clear();
    nav.crowd_seen.resize(nav.crowd_owners.len(), false);
    world
        .query::<(Entity, &mut Transform3D, &mut NavAgent3D)>()
        .for_each(|(entity, t, a)| {
            if !a.avoids() || a.state.crossing.is_some() {
                return;
            }
            // Component clones and restored transforms cannot inherit another entity's slot.
            let slot = a
                .state
                .crowd_id
                .take()
                .filter(|id| nav.crowd_owners.get(id.index() as usize) == Some(&Some(entity)));
            let valid = t.position.is_finite()
                && a.radius.is_finite()
                && a.radius > 0.0
                && a.radius <= nav.settings.agent_radius
                && a.speed.is_finite()
                && a.speed > 0.0
                && a.acceleration.is_finite()
                && a.acceleration > 0.0
                && a.avoidance_weight.is_finite()
                && a.avoidance_weight >= 0.0
                && a.neighbour_distance.is_finite()
                && a.neighbour_distance > 0.0
                && a.destination.is_none_or(|to| to.is_finite());
            if !valid {
                refuse(a, nav.settings.agent_radius);
                return;
            }
            let moved = t.position != a.state.expected_position;
            let changed = !changes.is_now(a.state.layout.as_ref());
            // The slot goes on when nothing moved the agent since; one that fell
            // off the mesh is put back when the mesh changes.
            let kept = slot.filter(|&id| {
                !moved
                    && c.agent(id).is_some_and(|agent| {
                        Vec3::from_array(agent.position()) == a.state.crowd_position
                            && !(changed && agent.state() == crowd::AgentState::Invalid)
                    })
            });
            if let Some(id) = slot.filter(|_| kept.is_none()) {
                let _ = c.remove_agent(id);
            }
            let mut at = t.position + o;
            if kept.is_none()
                && search.standing(|s| s.on_surface(at)).is_none()
                && let Some((_, ground)) = search.standing(|s| s.below(at))
            {
                // Above the mesh: down to the ground at its speed, then on.
                let ground = Vec3::from_array(ground);
                let down = a.speed * dt;
                if ground.distance(at) > down {
                    a.state.stop(NavAgentStatus::Moving);
                    t.position += (ground - at).normalize() * down;
                    a.state.velocity = (ground - at).normalize() * a.speed;
                    return;
                }
                at = ground;
            }
            let part = a.part().copied();
            let settled = part.is_some_and(|part| part.settled);
            let waits = part.is_some_and(|part| part.waits > 0);
            let speed = part.map_or(a.speed, |part| part.speed(a.speed));
            let mut p = crowd::AgentParams::default();
            p.radius = a.radius * 1.3;
            p.height = nav.settings.agent_height;
            p.max_speed = speed;
            p.max_acceleration = a.acceleration;
            p.collision_query_range = a.neighbour_distance;
            p.separation_weight = a.avoidance_weight;
            p.off_mesh = crowd::OffMeshMode::External;
            let filter = nav.filters.index(&a.rules);
            if let Some(new) = nav.filters.unsent(filter) {
                let _ = c.set_filter(filter, new);
            }
            p.query_filter_type = filter as _;
            if part.is_some_and(|part| part.is_near(t.position)) {
                // The places have room between them already: keeping further
                // away would hold it off its own.
                p.separation_weight = 0.0;
            }
            if kept.is_none() && !moved && a.state.speed > 0.0 {
                // A new slot stands still. An agent that was walking goes on at
                // its speed: up to there at once, and no faster this tick.
                p.max_speed = (a.state.speed + a.acceleration * dt).min(speed);
                p.max_acceleration = AT_ONCE;
            }
            a.state.crowd_id = kept.or_else(|| c.add_agent(&nav.mesh, at.to_array(), p).ok());
            let Some(id) = a.state.crowd_id else {
                // More agents than a crowd holds.
                a.state.stop(NavAgentStatus::NoRoute);
                return;
            };
            let slot = id.index() as usize;
            if slot >= nav.crowd_owners.len() {
                nav.crowd_owners.resize(slot + 1, None);
                nav.crowd_seen.resize(slot + 1, false);
            }
            nav.crowd_seen[slot] = true;
            nav.crowd_owners[slot] = Some(entity);
            let _ = c.set_agent_params(id, p);
            // One that has settled wants nothing more: the crowd leaves it
            // where it stands, and it pushes nobody.
            let to = a.destination.filter(|_| !settled);
            if settled
                && c.agent(id)
                    .is_some_and(|agent| agent.target_state() != crowd::TargetState::None)
            {
                let _ = c.set_goal(&nav.mesh, id, Goal::None);
            }
            let asked = !waits
                && (kept.is_none() || a.destination != a.state.planned_destination || a.rules != a.state.planned_rules);
            // The crowd finishes long searches over several ticks. Asking again
            // would start over, so a change waits until the route is there.
            let searching = !asked
                && c.agent(id).is_some_and(|agent| {
                    use crowd::TargetState as T;
                    matches!(
                        agent.target_state(),
                        T::Requesting | T::WaitingForQueue | T::WaitingForPath
                    )
                });
            let affected = asked
                || (changed
                    && !waits
                    && !searching
                    && to
                        .zip(c.agent(id).and_then(|agent| agent.detail()))
                        .is_some_and(|(to, agent)| {
                            crowd_affected(a, agent, changes, &nav.mesh, nav.filters.get(filter), to + o)
                        }));
            if affected {
                let _ = c.set_goal(&nav.mesh, id, Goal::None);
                if let Some(to) = to {
                    #[cfg(test)]
                    {
                        nav.plans += 1;
                    }
                    let stay = a.stay_if_unreachable;
                    search.filter.clone_from(nav.filters.get(filter));
                    if let Some((_, target, reach)) = search.way(t.position + o, to + o, stay, &mut corridor)
                        && let Some(&last) = corridor.last()
                    {
                        let left = Vec3::from_array(target).distance(t.position + o);
                        a.state.reach = if reach == Reach::CutOff && left <= a.radius {
                            Reach::Near
                        } else {
                            reach
                        };
                        let goal = Goal::Point {
                            poly: last,
                            pos: target,
                        };
                        let _ = c.set_goal(&nav.mesh, id, goal);
                    } else if !nav.told_off_mesh && search.is_off(t.position + o) {
                        say_off_the_mesh(&mut nav.told_off_mesh, entity, t.position);
                    }
                }
                a.state.planned_destination = a.destination;
                a.state.planned_rules = a.rules;
            }
            if changed && !searching && !waits {
                a.state.layout = Some(changes.now().clone());
            }
        });
    for (i, seen) in nav.crowd_seen.iter().enumerate() {
        if !seen && let Some(id) = c.handle_at(i as u32) {
            let _ = c.remove_agent(id);
            nav.crowd_owners[i] = None;
        }
    }
    for _ in 0..steps {
        let Ok(Budgeted::Complete(report)) = c.step(&nav.mesh, &mut Budget::unlimited()) else {
            // Half a step is no state to go on from: a new crowd takes over.
            nav.crowd = None;
            return;
        };
        let s = &mut nav.crowd_stats;
        s.steps += 1;
        s.agent_steps += u64::from(report.agents);
        // The backend counts what the searches could have taken.
        s.work += report.measured_work.saturating_sub(WHOLE_SEARCHES as u64);
    }
    world
        .query::<(Entity, &mut Transform3D, &mut NavAgent3D)>()
        .for_each(|(entity, t, a)| {
            if a.avoids()
                && let Some(agent) = a
                    .state
                    .crowd_id
                    .filter(|id| nav.crowd_owners.get(id.index() as usize) == Some(&Some(entity)))
                    .and_then(|id| c.agent(id)?.detail())
            {
                if let Some(link) = agent.off_mesh_reached() {
                    let (from, to) = (Vec3::from_array(link.start), Vec3::from_array(link.end));
                    let part = a.part().copied();
                    let speed = part.map_or(a.speed, |part| part.speed(a.speed));
                    let crossing = nav.links.crossing(&nav.mesh, link.poly, from, to, o);
                    // It left the crowd: the next step takes it over.
                    a.state.crossing = crossing.map(|c| c.begin(t.position, speed));
                    a.state.status = NavAgentStatus::Crossing;
                    a.state.crowd_id = None;
                    a.state.expected_position = t.position;
                    return;
                }
                a.state.crowd_position = Vec3::from_array(agent.npos);
                a.state.velocity = Vec3::from_array(agent.vel);
                a.state.speed = a.state.velocity.length();
                (a.state.status, a.state.remaining) = crowd_progress(a, agent);
                t.position = a.state.crowd_position - o;
                a.state.expected_position = t.position;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    const DT: f32 = 0.02;

    fn baked() -> NavMesh3D {
        let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::default());
        NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap()
    }

    /// Path followers and crowd agents crossing the plane, and an obstacle.
    fn agents(world: &mut World) -> Vec<Entity> {
        world.spawn((NavObstacle3D::cuboid(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 2.0),
        ),));
        (0..12)
            .map(|i| {
                let at = Vec3::new(i as f32 - 6.0, 0.0, -6.0);
                let agent = NavAgent3D {
                    destination: Some(Vec3::new(-at.x, 0.0, 6.0)),
                    avoidance: i % 2 == 0,
                    ..NavAgent3D::default()
                };
                world.spawn((Transform3D::at(at), agent))
            })
            .collect()
    }

    fn positions(world: &World, entities: &[Entity]) -> Vec<[u32; 3]> {
        entities
            .iter()
            .map(|&e| {
                world
                    .get::<Transform3D>(e)
                    .unwrap()
                    .position
                    .to_array()
                    .map(f32::to_bits)
            })
            .collect()
    }

    #[test]
    fn the_core_step_needs_only_its_inputs_and_matches_the_ctx_system() {
        // The core, on explicit state and a world without the resource.
        let mut nav = baked().state.unwrap();
        let mut world = World::new();
        let bare = agents(&mut world);
        let before = positions(&world, &bare);
        for _ in 0..150 {
            step(&mut nav, &mut world, DT);
        }

        // The public system, through a Ctx and the resource.
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        ctx.world.insert_resource(baked());
        let wrapped = agents(&mut ctx.world);
        for _ in 0..150 {
            ctx.set_in_sim(true);
            step_navmesh3d(&mut ctx);
            ctx.set_in_sim(false);
        }

        let moved = positions(&world, &bare);
        assert!(moved.iter().zip(&before).all(|(a, b)| a != b), "every agent walked");
        assert_eq!(moved, positions(&ctx.world, &wrapped));
        assert!(
            ctx.world.resource::<NavMesh3D>().state.is_some(),
            "the state is put back"
        );
    }

    #[test]
    fn the_resource_step_skips_bad_timesteps_and_missing_meshes_and_puts_the_state_back() {
        let mut world = World::new();
        let walker = agents(&mut world)[1];
        step_world(&mut world, DT); // No mesh yet: nothing happens.
        let start = world.get::<Transform3D>(walker).unwrap().position;
        world.insert_resource(baked());
        for dt in [0.0, -DT, f32::NAN, f32::INFINITY] {
            step_world(&mut world, dt);
            assert_eq!(world.get::<Transform3D>(walker).unwrap().position, start);
        }
        step_world(&mut world, DT);
        assert_ne!(world.get::<Transform3D>(walker).unwrap().position, start);
        assert!(world.resource::<NavMesh3D>().state.is_some());
    }

    /// The mesh of [`baked`] and the agents of [`agents`] around `at`.
    fn far_scene(ctx: &mut Ctx, at: Vec3) -> Vec<Entity> {
        let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(at));
        ctx.world
            .insert_resource(NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap());
        let entities = agents(&mut ctx.world);
        ctx.world.query::<&mut NavObstacle3D>().for_each(|o| o.center += at);
        for &e in &entities {
            ctx.world.get_mut::<Transform3D>(e).unwrap().position += at;
            let agent = ctx.world.get_mut::<NavAgent3D>(e).unwrap();
            agent.destination = agent.destination.map(|d| d + at);
        }
        entities
    }

    fn tick(ctx: &mut Ctx, n: usize) {
        for _ in 0..n {
            ctx.set_in_sim(true);
            step_navmesh3d(ctx);
            ctx.set_in_sim(false);
        }
    }

    fn places(ctx: &Ctx, entities: &[Entity]) -> Vec<Vec3> {
        entities
            .iter()
            .map(|&e| ctx.world.get::<Transform3D>(e).unwrap().position)
            .collect()
    }

    const FAR: Vec3 = Vec3::new(40960.0, 0.0, -24576.0);

    /// The agents of `far_scene` 48 km out after 100 ticks, measured from
    /// there: with `shift` the origin shifted there after 40 (with
    /// `follow` false the mesh is told nothing moved, the negative
    /// control); else the origin left at zero.
    fn walked_far(shift: bool, follow: bool) -> Vec<Vec3> {
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        let far = far_scene(&mut ctx, FAR);
        tick(&mut ctx, 40);
        if shift {
            let before = ctx.world.resource::<NavMesh3D>().state.as_ref().unwrap().offset;
            crate::origin::shift(&mut ctx, FAR);
            if !follow {
                // The mesh keeps the offset it had before the shift.
                ctx.world.resource_mut::<NavMesh3D>().state.as_mut().unwrap().offset = before;
            }
        }
        tick(&mut ctx, 60);
        let back = if shift { Vec3::ZERO } else { FAR };
        places(&ctx, &far).into_iter().map(|p| p - back).collect()
    }

    /// Where the crowd agents of `far_scene` around `at` are after 100
    /// ticks, measured from `at`. `from_zero`: the mesh is baked in the
    /// coordinates of its sources, as before bakes were measured from
    /// their middle (the negative control).
    fn crowd_walked(at: Vec3, from_zero: bool) -> Vec<Vec3> {
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        let entities = far_scene(&mut ctx, at);
        if from_zero {
            let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(at));
            let state = NavState::bake_from(&[source], NavBakeSettings::default(), Some(Vec3::ZERO)).unwrap();
            ctx.world.insert_resource(NavMesh3D {
                state: Some(state),
                stepped: false,
            });
        }
        tick(&mut ctx, 100);
        let crowd: Vec<Entity> = entities.into_iter().step_by(2).collect();
        places(&ctx, &crowd).into_iter().map(|p| p - at).collect()
    }

    #[test]
    fn crowd_agents_200_km_and_1000_km_out_avoid_each_other_as_at_zero() {
        let home = crowd_walked(Vec3::ZERO, false);
        let start: Vec<Vec3> = (0..6).map(|i| Vec3::new(2.0 * i as f32 - 6.0, 0.0, -6.0)).collect();
        assert!(
            home.iter().zip(&start).all(|(a, b)| a.distance(*b) > 1.0),
            "every crowd agent walked: {home:?}"
        );
        // 200 km out a game position is a multiple of 1/64 m, 1,000 km out
        // of 1/16 m: the crowd's own positions are kept in the mesh's
        // small numbers, and only rounded when they are handed back.
        for (at, rounding) in [
            (Vec3::new(200_704.0, 0.0, -150_528.0), 1.0 / 64.0),
            (Vec3::new(1_000_448.0, 0.0, -150_528.0), 1.0 / 16.0),
        ] {
            let far = crowd_walked(at, false);
            let off = far.iter().zip(&home).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
            // Negative control: the same mesh baked in the sources' own
            // coordinates, where the crowd steps in f32 that far out.
            let unbased = crowd_walked(at, true);
            let control = unbased
                .iter()
                .zip(&home)
                .map(|(a, b)| a.distance(*b))
                .fold(0.0, f32::max);
            eprintln!(
                "crowd {} km out: {off} m from the crowd at zero; baked from zero: {control} m",
                at.x / 1000.0
            );
            assert!(
                off <= rounding,
                "{} km out, the crowd walks {off} m from where it does at zero",
                at.x / 1000.0
            );
            assert!(
                control > 0.25,
                "{} km out, a mesh baked from zero walks its crowd as at zero too ({control} m): the check compares nothing",
                at.x / 1000.0
            );
        }
    }

    #[test]
    fn a_bake_is_measured_from_the_middle_of_its_sources_on_a_grid() {
        let at = |x: f32, z: f32| {
            let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(Vec3::new(x, 3.0, z)));
            let nav = NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap();
            nav.state.unwrap().origin
        };
        assert_eq!(at(0.0, 0.0), Vec3::ZERO);
        assert_eq!(at(400.0, -500.0), Vec3::ZERO, "within half a step of zero");
        // 200,100 / 1,024 = 195.4 steps and -150,000 / 1,024 = -146.5 steps.
        assert_eq!(at(200_100.0, -150_000.0), Vec3::new(199_680.0, 0.0, -149_504.0));
        // Queries and edges answer in the game's coordinates all the same.
        let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(Vec3::new(200_100.0, 0.0, 0.0)));
        let nav = NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap();
        let p = nav.sample_position(Vec3::new(200_101.0, 0.5, 1.0), 1.0).unwrap();
        // On the floor in x and z; Recast's surface stands up to a cell
        // or two above it.
        assert!(
            Vec2::new(p.x - 200_101.0, p.z - 1.0).length() < 0.1 && p.y.abs() < 0.25,
            "{p}"
        );
        let path = nav
            .find_path(Vec3::new(200_095.0, 0.0, 0.0), Vec3::new(200_105.0, 0.0, 0.0))
            .unwrap();
        assert!((path.last().unwrap().x - 200_105.0).abs() < 0.1, "{path:?}");
        let mut edges = 0;
        nav.for_each_edge(|a, _| {
            edges += 1;
            assert!((a.x - 200_100.0).abs() <= 11.0, "edges are where the floor is: {a}");
        });
        assert!(edges > 0);
    }

    #[test]
    fn agents_far_out_walk_on_across_an_origin_shift_as_at_the_origin() {
        let shifted = walked_far(true, true);
        let unshifted = walked_far(false, false);
        let mut home = Ctx::new(f64::from(DT), Vec2::ZERO);
        let near = far_scene(&mut home, Vec3::ZERO);
        tick(&mut home, 100);
        let home = places(&home, &near);
        let start: Vec<Vec3> = (0..12).map(|i| Vec3::new(i as f32 - 6.0, 0.0, -6.0)).collect();
        assert!(
            home.iter().zip(&start).all(|(a, b)| a.distance(*b) > 1.0),
            "every agent walked"
        );
        for i in 0..12 {
            let (s, u, h) = (shifted[i], unshifted[i], home[i]);
            if i % 2 == 0 {
                // Crowd agents: the crowd runs in the mesh's own coordinates,
                // measured from the middle of the bake, so it walks as the
                // crowd at zero does, and the shift changes nothing it does.
                // Unshifted, its positions are only rounded to the game's
                // f32 48 km out (4 mm) when they are handed back.
                assert!(
                    s.distance(h) < 1e-3,
                    "crowd agent {i}: {s} after the shift, {h} at the origin"
                );
                assert!(
                    u.distance(h) < 4e-3,
                    "crowd agent {i}: {u} unshifted, {h} at the origin"
                );
            } else {
                // Path followers walk in the game's coordinates: after the
                // shift, as at the origin, within the far bake's f32
                // rounding (4 mm cells 48 km out).
                assert!(
                    s.distance(h) < 0.05,
                    "agent {i}: {s} after the shift, {h} at the origin"
                );
            }
        }
        // Negative control: a mesh that didn't follow loses its agents.
        let stuck = walked_far(true, false);
        let off = stuck
            .iter()
            .zip(&shifted)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f32::max);
        assert!(
            off > 0.5,
            "a mesh that didn't follow passes too ({off} m): the check compares nothing"
        );
    }

    #[test]
    fn a_shifted_nav_mesh_answers_queries_and_takes_obstacles_in_the_games_coordinates() {
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(Vec3::new(8192.0, 0.0, 0.0)));
        ctx.world
            .insert_resource(NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap());
        crate::origin::shift(&mut ctx, Vec3::new(8192.0, 0.0, 0.0));
        let nav = ctx.world.resource_mut::<NavMesh3D>();
        let path = nav
            .find_path(Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0))
            .unwrap();
        assert!(
            path.iter().all(|p| p.x.abs() <= 10.0),
            "the path is near zero: {path:?}"
        );
        assert!(nav.sample_position(Vec3::new(1.0, 0.5, 1.0), 1.0).is_some());
        assert!(
            nav.sample_position(Vec3::new(8193.0, 0.5, 1.0), 1.0).is_none(),
            "not where it was"
        );
        nav.set_obstacles(&[NavObstacle3D::cuboid(Vec3::ZERO, Vec3::splat(40.0))]);
        assert!(
            nav.find_path(Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0))
                .is_err()
        );
        let mut edges = 0;
        nav.for_each_edge(|a, _| {
            edges += 1;
            assert!(a.x.abs() <= 11.0, "edges are drawn near zero: {a}");
        });
        assert!(edges > 0);
    }

    /// A 40 m floor cut in two by a wall with a door at x = -15 and one at
    /// x = 15, each 3 m wide.
    fn two_doors() -> NavMesh3D {
        let mut sources = vec![NavSource::from_mesh(&MeshData::plane(40.0), Transform3D::default())];
        for (x, width) in [(-18.25, 3.5), (0.0, 27.0), (18.25, 3.5)] {
            let mut at = Transform3D::at(Vec3::new(x, 1.5, 0.0));
            at.scale = Vec3::new(width, 3.0, 1.0);
            sources.push(NavSource::from_mesh(&MeshData::cube(1.0), at));
        }
        NavMesh3D::bake(&sources, NavBakeSettings::default()).unwrap()
    }

    fn door(x: f32) -> NavObstacle3D {
        NavObstacle3D::cuboid(Vec3::new(x, 1.0, 0.0), Vec3::new(3.0, 2.0, 0.8))
    }

    fn walker(avoidance: bool, at: Vec3, destination: Vec3) -> (Transform3D, NavAgent3D) {
        let agent = NavAgent3D {
            destination: Some(destination),
            avoidance,
            ..NavAgent3D::default()
        };
        (Transform3D::at(at), agent)
    }

    fn position(world: &World, e: Entity) -> Vec3 {
        world.get::<Transform3D>(e).unwrap().position
    }

    #[test]
    fn an_obstacle_makes_only_the_agents_plan_again_whose_route_it_can_affect() {
        for avoidance in [false, true] {
            let mut nav = two_doors().state.unwrap();
            let mut world = World::new();
            let obstacle = world.spawn((door(15.0),));
            // 100 agents walk along the wall on the left, 100 through the
            // left door. The obstacle opens and closes the right one.
            let agents: Vec<Entity> = (0..200)
                .map(|i| {
                    let at = Vec3::new(-18.0 + (i % 10) as f32 * 0.8, 0.0, 3.0 + (i / 10) as f32 * 0.8);
                    let to = if i < 100 { at + Vec3::X * 3.0 } else { at.with_z(-at.z) };
                    world.spawn(walker(avoidance, at, to))
                })
                .collect();
            step(&mut nav, &mut world, DT);
            assert_eq!(nav.plans, 200, "every agent plans once");
            let mut layouts = 0;
            for tick in 0..100 {
                let z = if tick % 10 < 5 { 0.0 } else { 12.0 };
                let o = world.get_mut::<NavObstacle3D>(obstacle).unwrap();
                o.center.z = z + tick as f32 * 0.001;
                let before = nav.changes.now().clone();
                step(&mut nav, &mut world, DT);
                layouts += usize::from(!Arc::ptr_eq(&before, nav.changes.now()));
            }
            assert!(layouts >= 10, "the obstacle did open and close polygons: {layouts}");
            assert_eq!(nav.plans, 200, "avoidance {avoidance}: nobody's route was affected");
            // Negative control: closing the left door is some agents' business.
            let o = world.get_mut::<NavObstacle3D>(obstacle).unwrap();
            *o = door(-15.0);
            step(&mut nav, &mut world, DT);
            let again = nav.plans - 200;
            assert!(
                (50..=150).contains(&again),
                "avoidance {avoidance}: {again} planned again"
            );
            assert!(agents.iter().all(|&e| position(&world, e).is_finite()));
        }
    }

    #[test]
    fn agents_take_a_door_that_opens_and_go_round_one_that_closes() {
        for avoidance in [false, true] {
            let mut nav = two_doors().state.unwrap();
            let mut world = World::new();
            let right = world.spawn((door(15.0),));
            let left = world.spawn((door(-15.0),));
            let (from, to) = (Vec3::new(10.0, 0.0, 4.0), Vec3::new(10.0, 0.0, -4.0));
            let e = world.spawn(walker(avoidance, from, to));
            let mut run = |world: &mut World, ticks: usize| {
                for _ in 0..ticks {
                    step(&mut nav, world, DT);
                }
            };
            run(&mut world, 100);
            let near = position(&world, e);
            assert!(
                (0.6..1.6).contains(&near.z) && (near.x - 10.0).abs() < 0.3,
                "no way there: it waits at the wall, at {near}"
            );
            // The far door opens: a long way round.
            world.despawn(left);
            run(&mut world, 100);
            let away = position(&world, e);
            assert!(
                away.x < 8.0,
                "avoidance {avoidance}: on its way to the far door, at {away}"
            );
            // The near one opens too: turning back is shorter.
            world.despawn(right);
            run(&mut world, 100);
            let back = position(&world, e);
            assert!(back.x > away.x + 2.0, "avoidance {avoidance}: turned back, at {back}");
            // And closes again in front of it: round the other way.
            world.spawn((door(15.0),));
            run(&mut world, 900);
            let there = position(&world, e);
            assert!(
                (there - to).with_y(0.0).length() < 0.3,
                "avoidance {avoidance}: arrived, at {there}"
            );
        }
    }

    #[test]
    fn a_world_rolled_back_across_an_obstacle_change_walks_on_exactly_as_it_did() {
        let mut nav = two_doors().state.unwrap();
        let mut world = World::new();
        let obstacle = world.spawn((door(15.0),));
        let agents: Vec<Entity> = (0..40)
            .map(|i| {
                let at = Vec3::new(i as f32 * 0.9 - 18.0, 0.0, 3.0 + (i % 5) as f32);
                world.spawn(walker(false, at, at.with_z(-at.z)))
            })
            .collect();
        // The obstacle goes from door to door, so routes close and open.
        let mut run = |world: &mut World, from: usize, to: usize| -> Vec<Vec<[u32; 3]>> {
            (from..to)
                .map(|tick| {
                    *world.get_mut::<NavObstacle3D>(obstacle).unwrap() =
                        door(if tick / 25 % 2 == 0 { 15.0 } else { -15.0 });
                    step(&mut nav, world, DT);
                    positions(world, &agents)
                })
                .collect()
        };
        run(&mut world, 0, 60);
        let mut saved = ponko_ecs::WorldSnapshot::new();
        world.save_snapshot(&mut saved).unwrap();
        // Back from several places, with the mesh left in other states.
        let first = run(&mut world, 60, 200);
        for until in [61, 76, 101, 200] {
            world.restore_snapshot(&saved).unwrap();
            let again = run(&mut world, 60, until);
            assert!(again == first[..until - 60], "up to tick {until}");
        }
    }

    #[test]
    fn an_agent_walks_on_when_avoidance_is_turned_on_or_off() {
        let mut nav = baked().state.unwrap();
        let mut world = World::new();
        let e = world.spawn(walker(true, Vec3::new(-8.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 0.0)));
        for avoidance in [true, false, true, false] {
            world.get_mut::<NavAgent3D>(e).unwrap().avoidance = avoidance;
            let before = position(&world, e);
            for _ in 0..40 {
                step(&mut nav, &mut world, DT);
            }
            assert!(position(&world, e).x > before.x + 1.8, "avoidance {avoidance}");
        }
    }

    #[test]
    fn crowd_agents_go_back_with_a_rolled_back_world_and_keep_their_speed() {
        let mut nav = baked().state.unwrap();
        let mut world = World::new();
        let e = world.spawn(walker(true, Vec3::new(-8.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 0.0)));
        for _ in 0..50 {
            step(&mut nav, &mut world, DT);
        }
        let mut saved = ponko_ecs::WorldSnapshot::new();
        world.save_snapshot(&mut saved).unwrap();
        let at = position(&world, e);
        for _ in 0..60 {
            step(&mut nav, &mut world, DT);
        }
        world.restore_snapshot(&saved).unwrap();
        step(&mut nav, &mut world, DT);
        let moved = position(&world, e).distance(at);
        assert!(
            (moved - 3.0 * DT).abs() < 0.01,
            "it walks on from where the world went back to: {moved} m in one tick"
        );
    }
}
