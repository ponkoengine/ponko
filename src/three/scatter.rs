//! Scatter files: forests, rocks and grass that find their places by rules
//! where somebody painted them. The file is JSON:
//!
//! ```json
//! {
//!   "format": "ponko-scatter", "version": 1, "seed": 1,
//!   "items": [{ "piece": "prefabs/pine.json", "weight": 3 }, { "piece": "models/rock.glb" }],
//!   "per_100_m2": 5, "min_distance": 2, "scale": [0.8, 1.2], "slope": [0, 35],
//!   "only_on": ["grass"], "beside_paths": 1.5,
//!   "painted": { "density": "forest-density.png", "from": [-64, -32] },
//!   "placed": [{ "id": 0, "item": 0, "position": [3, 0, 4], "scale": 1.4 }],
//!   "removed": [[12, 4, 0]]
//! }
//! ```
//!
//! The rules are those of [`ScatterRules`](super::ScatterRules). `painted`
//! is a grey picture of how dense it is, a pixel every metre, the first one
//! at `from`, counted from the entity. Pieces are named as assets, the
//! picture as beside the file.
//!
//! No piece is an entity: they are drawn as [instance
//! batches](crate::render::InstanceBatch) with a cell for every 32 painted
//! points, and only those near somebody have a collider.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat4, Vec2, Vec3, vec2};
use ponko_base::transform::compose3d;
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

use super::instances::InstanceBatchOptions;
use super::scatter_map::{MOST_OF_ALL, Piece, ScatterMap, Spot};
use super::{InstanceBatch, InstanceCell, LodGroup, Mesh, Model, ModelMaterial, ScatterId, TerrainMap};
use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::{Disabled, Hidden};
use crate::path::Path;
use crate::roads::{RoadEarth, RoadNetwork};

mod between;
pub(crate) use between::LineOfSight;

/// A path this far above or below the ground doesn't clear it: the way of a
/// camera or a bird.
const PATH_NEAR: f32 = 3.0;

/// Forests, rocks or grass from a scatter file (`"format":
/// "ponko-scatter"`), painted around the entity's
/// [`d3::Transform`](crate::d3::Transform).
///
/// The pieces come with the component however that arrives. They stand on the
/// ground of the [`TerrainFile`](crate::terrain::TerrainFile)s and follow it,
/// and they keep off paths and roads. None of them is an entity, so 50,000
/// trees cost the world and its saves nothing. Colliders are only there near
/// characters, moving bodies and [collider
/// foci](crate::d3::ColliderFocus).
///
/// ```json
/// { "Transform3D": {}, "ScatterFile": { "path": "scatter/forest.json" } }
/// ```
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, axe: Vec3) {
/// // The axe fells the nearest tree, and a save remembers it.
/// if let Some(tree) = ctx.scatter_near(axe, 2.0).first() {
///     ctx.remove_scatter(tree);
///     ctx.spawn_prefab("prefabs/falling_tree.json", tree.transform).expect("a falling tree");
/// }
/// # }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Component, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ScatterFile {
    /// The scatter file, an asset name.
    #[field(asset = "scatter")]
    pub path: String,
    /// The pieces the game took away, with
    /// [`Ctx::remove_scatter`](crate::ctx::Ctx::remove_scatter). Without its
    /// id in here a piece is back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<ScatterId>,
}

impl ScatterFile {
    /// The pieces of scatter file `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            removed: Vec::new(),
        }
    }
}

/// A tree, a rock, a tuft of grass of a [`ScatterFile`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScatterPiece {
    /// The entity with the [`ScatterFile`].
    pub scatter: Entity,
    /// Which of its pieces.
    pub id: ScatterId,
    /// What it is: the prefab or the model.
    pub piece: String,
    /// Where it is in the world.
    pub transform: Transform3D,
    /// The box around its models, two corners before `transform`: for a mark
    /// around it, or what is within reach. `None` until they are loaded.
    pub bounds: Option<(Vec3, Vec3)>,
}

/// Something of a piece that is drawn.
struct Part {
    batch: InstanceBatch,
    local: Mat4,
    /// Its nearest level, and its tint.
    mesh: Mesh,
    tint: Color,
}

/// Of which item, which part of it, and the pieces of a square of that.
type Drawn = (usize, usize, InstanceCell);

/// What an item looks like, and what of it is solid.
#[derive(Default)]
struct Look {
    parts: Vec<Part>,
    /// The boxes around its models: how they are placed, and two corners.
    boxes: Vec<(Mat4, Vec3, Vec3)>,
    #[cfg(feature = "physics3d")]
    solids: Vec<(Transform3D, crate::d3::Collider)>,
}

impl Look {
    /// The box around all of it.
    fn around(&self) -> Option<(Vec3, Vec3)> {
        let corners = self.boxes.iter().flat_map(|(at, low, high)| {
            (0..8).map(|i| {
                let take = |bit: u32| if i >> bit & 1 == 0 { *low } else { *high };
                at.transform_point3(Vec3::new(take(0).x, take(1).y, take(2).z))
            })
        });
        let all = corners.map(|corner| (corner, corner));
        all.reduce(|(low, high), (a, b)| (low.min(a), high.max(b)))
    }
}

/// A [`ScatterFile`] with its pieces.
struct Live {
    path: String,
    entity: Option<Entity>,
    at: Vec3,
    map: ScatterMap,
    /// Changed since it was read.
    changed: bool,
    /// What the game took, as the component says it.
    removed: Vec<ScatterId>,
    gone: BTreeSet<ScatterId>,
    /// It asks for more pieces than there can be, so there are none.
    too_many: bool,
    pieces: BTreeMap<(i32, i32), Vec<Piece>>,
    /// Squares whose pieces are to be found again, and to be drawn again.
    stale: BTreeSet<(i32, i32)>,
    undrawn: BTreeSet<(i32, i32)>,
    looks: Option<Vec<Look>>,
    cells: BTreeMap<(i32, i32), Vec<Drawn>>,
    hidden: bool,
    /// Those drawn by themselves, because they are looked through.
    fading: BTreeMap<ScatterId, between::Fading>,
    #[cfg(feature = "physics3d")]
    solid: solid::Solids,
}

/// The scatters of a game.
#[derive(Default)]
pub(crate) struct Scatters {
    list: Vec<Live>,
    /// Files that didn't load, so that each is told of once.
    broken: Vec<(Entity, String)>,
    world: Option<(u64, u64)>,
    /// Where the ground changed since the last look, in the world.
    ground: Vec<Rect>,
    paths: Vec<(Entity, Path, Transform3D)>,
    /// Those near the ground, as straight pieces.
    ways: Vec<[Vec3; 2]>,
    roads: RoadEarth,
    /// What the camera wants to see, from its rig each frame.
    pub(crate) sight: Option<LineOfSight>,
    /// How many pieces were ever faded.
    faded: u32,
}

impl Scatters {
    /// Notes that the ground changed there.
    pub(crate) fn ground_changed(&mut self, area: Rect) {
        if !self.list.is_empty() {
            self.ground.push(area);
        }
    }

    fn of(&self, e: Entity) -> Option<&Live> {
        self.list.iter().find(|s| s.entity == Some(e))
    }
}

impl Live {
    /// Has the pieces within `area` of the world look for their places again.
    fn look_again(&mut self, area: Rect) {
        let here = vec2(self.at.x, self.at.z);
        let far = self.map.neighbours() as f32 * self.map.square_width() + self.map.every();
        let (low, high) = (
            self.map.square_at(area.min - here - far),
            self.map.square_at(area.max - here + far),
        );
        let near = |at: &(i32, i32)| (low.0..=high.0).contains(&at.0) && (low.1..=high.1).contains(&at.1);
        let all = self.map.all_squares();
        self.stale.extend(all.into_iter().filter(near));
    }

    /// The squares from `low` to `high`, those with pieces.
    fn within(&self, low: (i32, i32), high: (i32, i32)) -> impl Iterator<Item = &Piece> {
        let columns = self.pieces.range((low.0, i32::MIN)..=(high.0.max(low.0), i32::MAX));
        let rows = columns.filter(move |((_, z), _)| (low.1..=high.1).contains(z));
        rows.flat_map(|(_, pieces)| pieces)
    }

    fn in_world(&self, piece: &Piece) -> Transform3D {
        Transform3D {
            position: self.at + piece.position,
            rotation: piece.rotation,
            scale: Vec3::splat(piece.scale),
        }
    }

    fn told(&self, scatter: Entity, piece: &Piece) -> ScatterPiece {
        ScatterPiece {
            scatter,
            id: piece.id,
            piece: self.map.items[piece.item].piece.clone(),
            transform: self.in_world(piece),
            bounds: self.looks.as_ref().and_then(|looks| looks.get(piece.item)?.around()),
        }
    }

    fn find(&self, id: ScatterId) -> Option<&Piece> {
        self.pieces.get(&self.map.square_of(id))?.iter().find(|p| p.id == id)
    }
}

fn say(what: &str) {
    ponko_base::messages::say_plain(ponko_base::messages::Level::Error, None, what);
}

/// The step that keeps the pieces of scatter files with their entities and on
/// the ground, run after the one of terrain files.
pub(crate) fn follow_files(ctx: &mut Ctx) {
    let mut there: Vec<(Entity, Vec3, bool)> = Vec::new();
    ctx.world
        .query::<(Entity, &Transform3D, &ScatterFile, Option<&Disabled>, Option<&Hidden>)>()
        .include_disabled()
        .for_each(|(e, t, _, off, hidden)| there.push((e, t.position, off.is_some() || hidden.is_some())));
    if there.is_empty() && ctx.gfx.files3d.scatters.list.is_empty() {
        return;
    }
    // Out of the way, for the context.
    let mut all = std::mem::take(&mut ctx.gfx.files3d.scatters);
    let replaced = crate::reflect::entities_replaced(&ctx.world, &mut all.world);
    for live in &mut all.list {
        let same = |e: Entity| {
            let file = ctx.world.get::<ScatterFile>(e);
            file.is_some_and(|f| f.path == live.path) && there.iter().any(|(t, ..)| *t == e)
        };
        if replaced || !live.entity.is_some_and(same) {
            live.entity = None;
        }
    }
    for &(e, at, hidden) in &there {
        let Some(file) = ctx.world.get::<ScatterFile>(e) else {
            continue;
        };
        let i = all.list.iter().position(|s| s.entity == Some(e)).or_else(|| {
            let fits = |s: &Live| s.entity.is_none() && !s.changed && s.path == file.path;
            let near = all.list.iter().position(|s| fits(s) && s.at == at);
            near.or_else(|| all.list.iter().position(fits))
        });
        let i = match i {
            Some(i) => i,
            None => {
                if all.broken.iter().any(|(of, path)| (*of, path) == (e, &file.path)) {
                    continue;
                }
                let path = file.path.clone();
                match read_file(ctx, &path) {
                    Ok(map) => all.list.push(Live {
                        stale: map.all_squares(),
                        path,
                        entity: Some(e),
                        at,
                        map,
                        changed: false,
                        removed: Vec::new(),
                        gone: BTreeSet::new(),
                        too_many: false,
                        pieces: BTreeMap::new(),
                        undrawn: BTreeSet::new(),
                        looks: None,
                        cells: BTreeMap::new(),
                        hidden,
                        fading: BTreeMap::new(),
                        #[cfg(feature = "physics3d")]
                        solid: Default::default(),
                    }),
                    Err(err) => {
                        say(&err.to_string());
                        all.broken.push((e, path));
                        continue;
                    }
                }
                all.list.len() - 1
            }
        };
        let live = &mut all.list[i];
        live.entity = Some(e);
        if live.at != at {
            live.at = at;
            live.stale.extend(live.map.all_squares());
        }
        if live.hidden != hidden {
            live.hidden = hidden;
            live.undrawn.extend(live.pieces.keys().copied());
        }
        let Some(file) = ctx.world.get::<ScatterFile>(e) else {
            continue;
        };
        if live.removed != file.removed {
            let now: BTreeSet<ScatterId> = file.removed.iter().copied().collect();
            let other = now.symmetric_difference(&live.gone);
            live.stale.extend(other.map(|id| live.map.square_of(*id)));
            live.removed.clone_from(&file.removed);
            live.gone = now;
        }
    }
    all.broken
        .retain(|(e, path)| ctx.world.get::<ScatterFile>(*e).is_some_and(|f| f.path == *path));
    for mut old in all.list.extract_if(.., |s| s.entity.is_none()) {
        free(ctx, &mut old);
    }
    let areas = follow_ways(ctx, &mut all);
    for live in &mut all.list {
        for area in &areas {
            live.look_again(*area);
        }
        find_places(ctx, live, &all.ways, &all.roads);
        #[cfg(feature = "physics3d")]
        solid::check(ctx, live);
    }
    ctx.gfx.files3d.scatters = all;
}

/// Reads scatter file `path`.
fn read_file(ctx: &Ctx, path: &str) -> Result<ScatterMap, Error> {
    let (origin, text) = ctx.assets.read_text(path)?;
    let sources = &ctx.assets.asset_sources;
    sources.image_limits().scope(&origin, || {
        ScatterMap::read(path, &text, &mut |name| {
            sources.find(name)?.into_bytes().map_err(|e| e.with_path(name))
        })
    })
}

/// Frees what is drawn and solid of one.
fn free(ctx: &mut Ctx, live: &mut Live) {
    for (_, _, cell) in std::mem::take(&mut live.cells).into_values().flatten() {
        ctx.gfx.free(cell);
    }
    for part in live.looks.take().into_iter().flatten().flat_map(|look| look.parts) {
        ctx.gfx.free(part.batch);
    }
    #[cfg(feature = "physics3d")]
    live.solid.clear(ctx);
}

/// Where the ground, the paths and the roads changed since the last time.
fn follow_ways(ctx: &mut Ctx, all: &mut Scatters) -> Vec<Rect> {
    let mut areas = std::mem::take(&mut all.ground);
    let mut i = 0;
    let mut same = true;
    ctx.world
        .query::<(Entity, &Path, &Transform3D)>()
        .for_each(|(e, path, at)| {
            let known = all.paths.get(i);
            same &= known.is_some_and(|(of, was, place)| (*of, place) == (e, at) && was == path);
            i += 1;
        });
    if !same || i != all.paths.len() || !areas.is_empty() && i > 0 {
        let old = std::mem::take(&mut all.ways);
        all.paths.clear();
        let paths = &mut all.paths;
        ctx.world
            .query::<(Entity, &Path, &Transform3D)>()
            .for_each(|(e, path, at)| paths.push((e, path.clone(), *at)));
        for (_, path, at) in &all.paths {
            let place = at.matrix();
            let line: Vec<Vec3> = path.line().into_iter().map(|p| place.transform_point3(p)).collect();
            for ends in line.windows(2) {
                let middle = (ends[0] + ends[1]) * 0.5;
                let ground = ctx.terrain_height(middle.x, middle.z);
                if ground.is_none_or(|h| (h - middle.y).abs() < PATH_NEAR) {
                    all.ways.push([ends[0], ends[1]]);
                }
            }
        }
        if old != all.ways {
            for [a, b] in old.iter().chain(&all.ways) {
                let far = 20.0;
                let (a, b) = (vec2(a.x, a.z), vec2(b.x, b.z));
                areas.push(Rect {
                    min: a.min(b) - far,
                    max: a.max(b) + far,
                });
            }
        }
    }
    match ctx.world.get_resource::<RoadNetwork>() {
        Some(roads) => areas.extend(all.roads.follow(roads)),
        // Another level, one without roads.
        None if all.roads.roads().pieces().len() > 0 => {
            areas.extend(all.roads.follow(&RoadNetwork::default()));
        }
        None => {}
    }
    areas
}

/// How far `at` is from the line between `a` and `b`, seen from above.
fn away(at: Vec2, [a, b]: &[Vec3; 2]) -> f32 {
    let (a, b) = (vec2(a.x, a.z), vec2(b.x, b.z));
    let along = b - a;
    let part = (at - a).dot(along) / along.length_squared().max(1e-9);
    at.distance(a + along * part.clamp(0.0, 1.0))
}

/// Finds the pieces of the stale squares of `live`.
fn find_places(ctx: &Ctx, live: &mut Live, ways: &[[Vec3; 2]], roads: &RoadEarth) {
    if live.stale.is_empty() {
        return;
    }
    let too_many = live.map.too_many();
    if too_many.is_some() != live.too_many {
        live.too_many = too_many.is_some();
        live.stale.extend(live.map.all_squares());
        live.stale.extend(live.pieces.keys().copied());
        if let Some(all) = too_many {
            say(&format!(
                "scatter file \"{}\": about {all} pieces, but there can be {MOST_OF_ALL} at most, so none are shown: \
                 lower \"per_100_m2\", or raise \"min_distance\"",
                live.path
            ));
        }
    }
    let mut stale = std::mem::take(&mut live.stale);
    let there = live.map.all_squares();
    stale.retain(|at| there.contains(at) || live.pieces.contains_key(at));
    let here = vec2(live.at.x, live.at.z);
    let grounds = super::terrain_file::grounds(ctx);
    let rules = &live.map.rules;
    // Which layers of each ground the pieces can be on.
    let layers: Vec<Vec<bool>> = grounds
        .iter()
        .map(|(_, map)| {
            let of = |name: &str| rules.only_on.iter().any(|want| want == name);
            map.layers().iter().map(|layer| of(layer.surface_name())).collect()
        })
        .collect();
    let ground = |at: Vec2| {
        let mut best: Option<Spot> = None;
        for ((corner, map), wanted) in grounds.iter().zip(&layers) {
            let (x, z) = (at.x + here.x - corner.x, at.y + here.y - corner.z);
            let Some(height) = map.height_at(x, z) else { continue };
            let height = height + corner.y - live.at.y;
            if best.is_none_or(|b| height > b.height) {
                best = Some(Spot {
                    height,
                    normal: map.normal_at(x, z).unwrap_or(Vec3::Y),
                    allowed: rules.only_on.is_empty() || is_on(map, wanted, x, z),
                });
            }
        }
        best
    };
    let beside = rules.beside_paths;
    let roads = roads.roads();
    let squares: Vec<(i32, i32)> = stale.into_iter().collect();
    let width = live.map.square_width();
    let one = |square: (i32, i32)| {
        if live.too_many {
            return Vec::new();
        }
        let low = here + vec2(square.0 as f32, square.1 as f32) * width;
        let near = |way: &&[Vec3; 2]| {
            let (a, b) = (vec2(way[0].x, way[0].z), vec2(way[1].x, way[1].z));
            a.min(b).cmple(low + width + beside).all() && a.max(b).cmpge(low - beside).all()
        };
        let ways: Vec<&[Vec3; 2]> = if beside < 0.0 {
            Vec::new()
        } else {
            ways.iter().filter(near).collect()
        };
        let free = |at: Vec2, _: f32| {
            let at = at + here;
            beside < 0.0 || (ways.iter().all(|way| away(at, way) >= beside) && roads.beside(at) >= beside.max(1e-3))
        };
        let mut out = Vec::new();
        live.map
            .pieces(square, &ground, &free, &|id| live.gone.contains(&id), &mut out);
        out
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let found: Vec<Vec<Piece>> = if squares.len() < 24 || threads == 1 || cfg!(target_arch = "wasm32") {
        squares.iter().map(|at| one(*at)).collect()
    } else {
        let part = squares.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let one = &one;
            let work: Vec<_> = squares
                .chunks(part)
                .map(|some| scope.spawn(move || some.iter().map(|at| one(*at)).collect::<Vec<_>>()))
                .collect();
            let done = work.into_iter().map(|w| w.join());
            done.flat_map(|w| w.unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        })
    };
    for (at, pieces) in squares.into_iter().zip(found) {
        let was = if pieces.is_empty() {
            live.pieces.remove(&at)
        } else {
            live.pieces.insert(at, pieces)
        };
        if was.as_ref() != live.pieces.get(&at) {
            live.undrawn.insert(at);
            #[cfg(feature = "physics3d")]
            live.solid.moved(at);
        }
    }
}

/// How far along `dir` the way from `from` comes into the box between two
/// corners: 0 if it begins in it.
fn through(from: Vec3, dir: Vec3, low: Vec3, high: Vec3) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for i in 0..3 {
        if dir[i] == 0.0 {
            if !(low[i]..=high[i]).contains(&from[i]) {
                return None;
            }
            continue;
        }
        let (a, b) = ((low[i] - from[i]) / dir[i], (high[i] - from[i]) / dir[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

/// Whether the ground at a place shows mostly `wanted` layers.
fn is_on(map: &TerrainMap, wanted: &[bool], x: f32, z: f32) -> bool {
    let last = map.weight_side().saturating_sub(1);
    let at = |v: f32| ((v / map.size() * last as f32).round() as usize).min(last);
    if last == 0 {
        return false;
    }
    let weights = map.weights_at(at(x), at(z));
    let some = weights.iter().zip(wanted).filter(|(_, wanted)| **wanted);
    let all: u32 = weights.iter().map(|w| u32::from(*w)).sum();
    some.map(|(w, _)| u32::from(*w)).sum::<u32>() * 2 > all
}

/// What the prefab or the model `name` looks like, and what of it is solid.
fn look_of(ctx: &mut Ctx, name: &str, map: &ScatterMap) -> Result<Look, Error> {
    let mut look = Look::default();
    let mut shown: Vec<(Transform3D, LodGroup, Color)> = Vec::new();
    if crate::scene::is_gltf(name) {
        shown.push((Transform3D::default(), levels_of(ctx, name)?, Color::WHITE));
        #[cfg(feature = "physics3d")]
        look.solids
            .extend(ctx.collider_said_of(name).map(|c| (Transform3D::default(), c)));
    } else {
        let (mut world, root) = ctx.prefab_apart(name)?;
        let base = Transform3D {
            position: Vec3::ZERO,
            ..world.get::<Transform3D>(root).copied().unwrap_or_default()
        };
        let mut parts = Vec::new();
        world
            .query::<(
                Entity,
                &Transform3D,
                Option<&Model>,
                Option<&LodGroup>,
                Option<&ModelMaterial>,
            )>()
            .for_each(|(e, at, model, group, material)| {
                let at = if e == root { base } else { compose3d(&base, at) };
                parts.push((e, at, model.copied(), group.cloned(), material.copied()));
            });
        for (e, at, model, group, material) in parts {
            let file = model.and_then(|m| ctx.gfx.mesh_names.name(m.mesh.id).map(|name| name.to_string()));
            if let Some(group) = group {
                shown.push((at, group, Color::WHITE));
            } else if let Some(model) = model {
                let group = match (&file, material) {
                    (Some(file), Some(ModelMaterial(material))) => dressed(ctx, file, material)?,
                    (Some(file), None) if crate::scene::is_gltf(file) => levels_of(ctx, file)?,
                    _ => one_level(model.mesh),
                };
                shown.push((at, group, model.color));
            }
            #[cfg(feature = "physics3d")]
            {
                let own = world.get::<crate::d3::Collider>(e).copied();
                let own = own.or_else(|| ctx.collider_said_of(file.as_deref()?));
                look.solids.extend(own.filter(|c| !c.sensor).map(|c| (at, c)));
            }
            #[cfg(not(feature = "physics3d"))]
            let _ = e;
        }
    }
    let [small, large] = map.rules.scale;
    let far = map.rules.distance.unwrap_or(f32::INFINITY);
    for (at, group, tint) in shown {
        let size = at.scale.abs().max_element() * (small + large) * 0.5;
        let fov = ctx.scene3d.camera.fov_y;
        let Some(mut levels) = group.instance_levels(size, fov, &ctx.scene3d.lod) else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "its levels of detail are put together of parts, which a scatter can't draw",
            ));
        };
        let bends = |level: &super::InstanceLevel| {
            let skins = &ctx.gfx.assets3d.skins;
            skins.get(level.mesh.slot() as usize).is_some_and(Option::is_some)
        };
        if levels.iter().any(bends) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "it has a skeleton, and a scatter only takes still models",
            ));
        }
        levels.retain(|level| level.min_distance < far);
        for level in &mut levels {
            level.max_distance = level.max_distance.min(far);
        }
        if levels.is_empty() {
            continue;
        }
        let around = ctx.gfx.assets3d.live_box(levels[0].mesh.id);
        look.boxes.extend(around.map(|(low, high)| (at.matrix(), low, high)));
        let options = InstanceBatchOptions::default()
            .with_cell_size(map.square_width())
            .with_cast_shadows(map.rules.shadows)
            .with_tint(tint);
        let batch = ctx.gfx.create_instance_batch_levels(&levels, &[], &[], options);
        look.parts.push(Part {
            batch,
            local: at.matrix(),
            mesh: levels[0].mesh,
            tint,
        });
    }
    Ok(look)
}

fn one_level(mesh: Mesh) -> LodGroup {
    let shown = vec![crate::render::LodRenderer::new(mesh)];
    LodGroup::new(1.0, vec![crate::render::LodLevel::new(0.0, shown)])
}

fn levels_of(ctx: &mut Ctx, file: &str) -> Result<LodGroup, Error> {
    let levels = ctx.gfx.try_load_mesh_levels(file)?;
    Ok(levels.lod_group())
}

/// The model in `file` all of `material`.
fn dressed(ctx: &mut Ctx, file: &str, material: super::Material) -> Result<LodGroup, Error> {
    let data = ctx.gfx.try_load_mesh_data(file)?;
    Ok(one_level(ctx.gfx.try_create_mesh(&data, material)?))
}

/// The looks of the items of `live`, made at the first need.
fn need_looks(ctx: &mut Ctx, live: &mut Live) {
    if live.looks.is_some() {
        return;
    }
    let names: Vec<String> = live.map.items.iter().map(|i| i.piece.clone()).collect();
    let mut looks = Vec::with_capacity(names.len());
    for name in names {
        let look = look_of(ctx, &name, &live.map).unwrap_or_else(|e| {
            say(&format!("scatter file \"{}\": \"{name}\": {e}", live.path));
            Look::default()
        });
        looks.push(look);
    }
    live.looks = Some(looks);
}

/// Hands the pieces that changed to the renderer.
pub(crate) fn draw_files(ctx: &mut Ctx) {
    ctx.gfx.assets3d.loose.clear();
    if ctx.gfx.files3d.scatters.list.is_empty() || ctx.gfx.renderer.is_none() {
        return;
    }
    let mut all = std::mem::take(&mut ctx.gfx.files3d.scatters);
    for live in &mut all.list {
        between::follow(ctx, live, all.sight, &mut all.faded);
        if live.undrawn.is_empty() {
            continue;
        }
        need_looks(ctx, live);
        let mut placed: Vec<Mat4> = Vec::new();
        for at in std::mem::take(&mut live.undrawn) {
            let mut old = live.cells.remove(&at).unwrap_or_default();
            let mut new = Vec::new();
            let pieces = if live.hidden { None } else { live.pieces.get(&at) };
            for (i, look) in live.looks.iter().flatten().enumerate() {
                for (k, part) in look.parts.iter().enumerate() {
                    placed.clear();
                    let of = pieces.into_iter().flatten();
                    let of = of.filter(|p| p.item == i && !live.fading.contains_key(&p.id));
                    placed.extend(of.map(|p| live.in_world(p).matrix() * part.local));
                    if placed.is_empty() {
                        continue;
                    }
                    let known = old.iter().position(|(item, part, _)| (*item, *part) == (i, k));
                    let cell = match known {
                        Some(known) => {
                            let cell = old.swap_remove(known).2;
                            ctx.gfx.replace_instance_cell(cell, &placed, &[]);
                            cell
                        }
                        None => ctx.gfx.add_instance_cell(part.batch, &placed, &[]),
                    };
                    new.push((i, k, cell));
                }
            }
            for (_, _, cell) in old {
                ctx.gfx.free(cell);
            }
            if !new.is_empty() {
                live.cells.insert(at, new);
            }
        }
    }
    ctx.gfx.files3d.scatters = all;
}

/// # Scattered pieces
impl Ctx {
    /// The pieces of all [`ScatterFile`]s within `radius` of `point`, the
    /// nearest first: which tree the axe hits, where the berries are.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx, player: Vec3) -> bool {
    /// ctx.scatter_near(player, 1.5).iter().any(|near| near.piece == "prefabs/berry_bush.json")
    /// # }
    /// ```
    #[must_use]
    pub fn scatter_near(&self, point: Vec3, radius: f32) -> Vec<ScatterPiece> {
        let mut out: Vec<(f32, ScatterPiece)> = Vec::new();
        for live in &self.gfx.files3d.scatters.list {
            let Some(scatter) = live.entity else { continue };
            let here = point - live.at;
            let (low, high) = (
                live.map.square_at(vec2(here.x, here.z) - radius),
                live.map.square_at(vec2(here.x, here.z) + radius),
            );
            for piece in live.within(low, high) {
                let far = piece.position.distance(here);
                if far <= radius {
                    out.push((far, live.told(scatter, piece)));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, piece)| piece).collect()
    }

    /// Takes a piece away: a felled tree, a picked flower. False if it is
    /// gone already. The [`ScatterFile`] notes it, so a save remembers it;
    /// the file stays as it is.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, stump: Entity) {
    /// // What a ray hit is a piece?
    /// if let Some(tree) = ctx.scatter_piece(stump) {
    ///     ctx.remove_scatter(&tree);
    /// }
    /// # }
    /// ```
    pub fn remove_scatter(&mut self, piece: &ScatterPiece) -> bool {
        let Some(file) = self.world.get_mut::<ScatterFile>(piece.scatter) else {
            return false;
        };
        if file.removed.contains(&piece.id) {
            return false;
        }
        file.removed.push(piece.id);
        let list = &mut self.gfx.files3d.scatters.list;
        let Some(live) = list.iter_mut().find(|s| s.entity == Some(piece.scatter)) else {
            return true;
        };
        // At once, for what asks in the same tick.
        live.removed.push(piece.id);
        live.gone.insert(piece.id);
        let at = live.map.square_of(piece.id);
        let Some(pieces) = live.pieces.get_mut(&at) else {
            return false;
        };
        let before = pieces.len();
        pieces.retain(|p| p.id != piece.id);
        let was = pieces.len() != before;
        live.undrawn.insert(at);
        #[cfg(feature = "physics3d")]
        {
            live.solid.moved(at);
            for e in live.solid.take(piece.id, &mut self.world) {
                self.world.despawn(e);
            }
        }
        was
    }

    /// The piece whose collider is on `entity`, as a ray, a contact or an
    /// overlap gives it; `None` for everything else.
    #[cfg(feature = "physics3d")]
    #[must_use]
    pub fn scatter_piece(&self, entity: Entity) -> Option<ScatterPiece> {
        let of = self.world.get::<solid::OfPiece>(entity)?;
        let live = self.gfx.files3d.scatters.of(of.scatter)?;
        Some(live.told(of.scatter, live.find(of.id)?))
    }

    /// The first piece that a ray from `from` along `dir` meets, and how far
    /// away that is in lengths of `dir`: the tree under the pointer. It goes
    /// by the boxes around the pieces' models, so it needs no colliders and
    /// sees neither the ground nor anything else.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, eye: Vec3, towards: Vec3) {
    /// if let Some((away, tree)) = ctx.scatter_hit(eye, towards)
    ///     && away < 100.0
    /// {
    ///     ctx.remove_scatter(&tree);
    /// }
    /// # }
    /// ```
    pub fn scatter_hit(&mut self, from: Vec3, dir: Vec3) -> Option<(f32, ScatterPiece)> {
        let mut all = std::mem::take(&mut self.gfx.files3d.scatters);
        let mut best: Option<(f32, ScatterPiece)> = None;
        for live in all
            .list
            .iter_mut()
            .filter(|live| !live.hidden && !live.pieces.is_empty())
        {
            let Some(scatter) = live.entity else { continue };
            need_looks(self, live);
            let looks = live.looks.as_deref().unwrap_or_default();
            // How far a piece reaches out of its square, at most.
            let corner = |(at, low, high): &(Mat4, Vec3, Vec3)| {
                let reach = low.abs().max(high.abs()).length();
                at.w_axis.truncate().length() + reach * at.to_scale_rotation_translation().0.abs().max_element()
            };
            let wide = looks
                .iter()
                .flat_map(|look| &look.boxes)
                .map(corner)
                .fold(0.0, f32::max);
            let width = live.map.square_width();
            let from = from - live.at;
            for (at, pieces) in &live.pieces {
                let most = pieces.iter().map(|p| p.scale.abs()).fold(0.0, f32::max) * wide;
                let low = vec2(at.0 as f32, at.1 as f32) * width - most;
                let column = [
                    low.extend(f32::NEG_INFINITY),
                    (low + width + 2.0 * most).extend(f32::INFINITY),
                ];
                let [low, high] = column.map(|p| Vec3::new(p.x, p.z, p.y));
                if through(from, dir, low, high).is_none() {
                    continue;
                }
                for piece in pieces {
                    let place =
                        Mat4::from_scale_rotation_translation(Vec3::splat(piece.scale), piece.rotation, piece.position);
                    for (at, low, high) in looks.get(piece.item).map_or(&[][..], |look| &look.boxes) {
                        let back = (place * *at).inverse();
                        let met = through(back.transform_point3(from), back.transform_vector3(dir), *low, *high);
                        if let Some(far) = met.filter(|far| best.as_ref().is_none_or(|(best, _)| far < best)) {
                            best = Some((far, live.told(scatter, piece)));
                        }
                    }
                }
            }
        }
        self.gfx.files3d.scatters = all;
        best
    }

    /// How many pieces the scatter of `entity` has now.
    #[must_use]
    pub fn scatter_count(&self, entity: Entity) -> usize {
        let live = self.gfx.files3d.scatters.of(entity);
        live.map_or(0, |live| live.pieces.values().map(Vec::len).sum())
    }

    /// What the scatter file of `entity` says; `None` if it has none.
    #[must_use]
    pub fn scatter(&self, entity: Entity) -> Option<&ScatterMap> {
        self.gfx.files3d.scatters.of(entity).map(|live| &live.map)
    }

    /// Changes the scatter of `entity` while the game runs: a fire that
    /// leaves nothing growing, a farmer who plants. `None`, and nothing done,
    /// for an entity without one. The file stays as it is, and a save holds
    /// only its name.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, forest: Entity) {
    /// // Nothing grows on these 8 m x 8 m any more.
    /// ctx.edit_scatter(forest, |map| {
    ///     for (x, z) in (0..8).flat_map(|z| (0..8).map(move |x| (x, z))) {
    ///         map.set_density(ivec2(x, z), 0);
    ///     }
    /// });
    /// # }
    /// ```
    pub fn edit_scatter<R>(&mut self, entity: Entity, edit: impl FnOnce(&mut ScatterMap) -> R) -> Option<R> {
        let list = &mut self.gfx.files3d.scatters.list;
        let at = list.iter().position(|s| s.entity == Some(entity))?;
        let mut live = list.remove(at);
        let before = live.map.clone();
        let out = edit(&mut live.map);
        live.changed = true;
        live.stale.extend(live.map.changed_since(&before));
        let looks = |map: &ScatterMap| {
            let items: Vec<String> = map.items.iter().map(|i| i.piece.clone()).collect();
            (items, map.rules.scale, map.rules.distance, map.rules.shadows)
        };
        if looks(&live.map) != looks(&before) {
            free(self, &mut live);
            live.undrawn.extend(live.pieces.keys().copied());
        }
        self.gfx.files3d.scatters.list.insert(at, live);
        Some(out)
    }

    /// Reads scatter file `path` again, because it changed on the disk, and
    /// puts it in place of what was read from it before.
    ///
    /// # Errors
    /// Says which file doesn't read and why. The pieces stay as they were
    /// then.
    pub fn reload_scatter(&mut self, path: &str) -> Result<(), Error> {
        let map = read_file(self, path)?;
        let list = &self.gfx.files3d.scatters.list;
        let of: Vec<Entity> = list
            .iter()
            .filter(|s| s.path == path)
            .filter_map(|s| s.entity)
            .collect();
        for e in of {
            self.edit_scatter(e, |old| old.clone_from(&map));
        }
        for live in &mut self.gfx.files3d.scatters.list {
            live.changed &= live.path != path;
        }
        Ok(())
    }
}

#[cfg(feature = "physics3d")]
mod solid {
    //! Colliders for the pieces near somebody.

    use super::*;
    use crate::collision::BodyKind;
    use crate::d3::{Character, ColliderFocus, RigidBody, SquareColliderFocus};
    use crate::three::ground_entity::Owned;

    /// How near a character or a moving body has to be.
    const NEAR: f32 = 12.0;

    /// On a collider of a piece: which one.
    #[derive(Component, Clone, Copy, Debug)]
    pub struct OfPiece {
        pub scatter: Entity,
        pub id: ScatterId,
    }

    /// Those that a scatter has now.
    pub struct Solids {
        owned: Owned,
        there: BTreeMap<ScatterId, Vec<Entity>>,
        /// Squares whose pieces changed since.
        moved: BTreeSet<(i32, i32)>,
        /// Around whom they are.
        around: Vec<(Vec3, f32)>,
    }

    impl Default for Solids {
        fn default() -> Self {
            Self {
                owned: Owned::new(),
                there: BTreeMap::new(),
                moved: BTreeSet::new(),
                around: Vec::new(),
            }
        }
    }

    impl Solids {
        pub fn moved(&mut self, at: (i32, i32)) {
            self.moved.insert(at);
        }

        pub fn take(&mut self, id: ScatterId, world: &mut ponko_ecs::World) -> Vec<Entity> {
            let gone = self.there.remove(&id).unwrap_or_default();
            if !gone.is_empty() {
                self.owned.changed(world);
            }
            gone
        }

        pub fn clear(&mut self, ctx: &mut Ctx) {
            for e in std::mem::take(&mut self.there).into_values().flatten() {
                ctx.world.despawn(e);
            }
            self.owned.changed(&mut ctx.world);
            self.around.clear();
        }
    }

    /// Notices a load or a rollback that took them.
    pub fn check(ctx: &mut Ctx, live: &mut Live) {
        if live.solid.owned.replaced(&mut ctx.world) {
            live.solid.there.clear();
            live.solid.around.clear();
        }
    }

    /// Whoever could run into a piece, and how far around it matters. A
    /// place within the same 4 m counts once.
    fn movers(ctx: &mut Ctx) -> Vec<(Vec3, f32)> {
        let grid = |at: Vec3| (at / 4.0).round() * 4.0;
        let mut out: Vec<(Vec3, f32)> = Vec::new();
        let world = &mut ctx.world;
        world
            .query::<(&Transform3D, &ColliderFocus)>()
            .for_each(|(t, f)| out.push((grid(t.position), f.radius + 4.0)));
        world
            .query::<(&Transform3D, &SquareColliderFocus)>()
            .for_each(|(t, f)| out.push((grid(t.position), f.radius * 1.42 + 4.0)));
        world
            .query::<(&Transform3D, &Character)>()
            .for_each(|(t, _)| out.push((grid(t.position), NEAR)));
        world
            .query::<(&Transform3D, &RigidBody)>()
            .filter::<ponko_ecs::Without<Character>>()
            .for_each(|(t, body)| {
                if body.kind == BodyKind::Dynamic {
                    out.push((grid(t.position), NEAR));
                }
            });
        out.retain(|(at, far)| at.is_finite() && far.is_finite());
        let key = |(at, far): &(Vec3, f32)| [at.x, at.y, at.z, *far].map(f32::to_bits);
        out.sort_unstable_by_key(key);
        out.dedup();
        out
    }

    /// Before a tick: gives the pieces near somebody their colliders, and
    /// takes them from the others.
    pub(crate) fn near_somebody(ctx: &mut Ctx) {
        if ctx.gfx.files3d.scatters.list.is_empty() {
            return;
        }
        let around = movers(ctx);
        let mut all = std::mem::take(&mut ctx.gfx.files3d.scatters);
        for live in &mut all.list {
            let Some(scatter) = live.entity else { continue };
            check(ctx, live);
            if live.solid.around == around && live.solid.moved.is_empty() {
                continue;
            }
            let off = live.hidden && ctx.world.has::<Disabled>(scatter);
            if !around.is_empty() && !live.pieces.is_empty() {
                need_looks(ctx, live);
            }
            let looks = live.looks.as_deref().unwrap_or_default();
            let mut wanted: BTreeMap<ScatterId, Piece> = BTreeMap::new();
            for (at, far) in around
                .iter()
                .filter(|_| !off && looks.iter().any(|l| !l.solids.is_empty()))
            {
                let here = *at - live.at;
                let place = vec2(here.x, here.z);
                let (low, high) = (live.map.square_at(place - *far), live.map.square_at(place + *far));
                for piece in live.within(low, high) {
                    let near = vec2(piece.position.x, piece.position.z).distance_squared(place) <= far * far;
                    if near && looks.get(piece.item).is_some_and(|l| !l.solids.is_empty()) {
                        wanted.insert(piece.id, *piece);
                    }
                }
            }
            let mut gone = Vec::new();
            let moved = std::mem::take(&mut live.solid.moved);
            live.solid.there.retain(|id, entities| {
                let stays = wanted.contains_key(id) && !moved.contains(&live.map.square_of(*id));
                if !stays {
                    gone.append(entities);
                }
                stays
            });
            let mut changed = !gone.is_empty();
            for e in gone {
                ctx.world.despawn(e);
            }
            for (id, piece) in wanted {
                if live.solid.there.contains_key(&id) {
                    continue;
                }
                let at = Transform3D {
                    position: live.at + piece.position,
                    rotation: piece.rotation,
                    scale: Vec3::splat(piece.scale),
                };
                let solids = &looks[piece.item].solids;
                let spawn = |(local, collider): &(Transform3D, crate::d3::Collider)| {
                    ctx.world.spawn_derived((
                        compose3d(&at, local),
                        RigidBody::fixed(),
                        *collider,
                        OfPiece { scatter, id },
                        crate::reflect::NotSaved,
                        live.solid.owned.mark(),
                    ))
                };
                let entities = solids.iter().map(spawn).collect();
                live.solid.there.insert(id, entities);
                changed = true;
            }
            if changed {
                live.solid.owned.changed(&mut ctx.world);
            }
            live.solid.around.clone_from(&around);
        }
        ctx.gfx.files3d.scatters = all;
    }
}
#[cfg(feature = "physics3d")]
pub(crate) use solid::near_somebody;
