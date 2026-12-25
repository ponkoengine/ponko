//! Terrain files: ground kept in `assets/` rather than made in code. The
//! file is JSON:
//!
//! ```json
//! {
//!   "format": "ponko-terrain", "version": 1,
//!   "size": 64.0,
//!   "heights": "hill-heights.png", "low": -8.0, "high": 24.0,
//!   "holes": "hill-holes.png",
//!   "layers": [
//!     { "texture": "grass.png", "size": 4.0 },
//!     { "texture": "rock.png", "normal": "rock-normal.png", "size": 6.0, "rule": { "min_slope": 40.0 } }
//!   ],
//!   "weights": ["hill-weights.png"], "painted": "hill-painted.png",
//!   "roughness": 0.9
//! }
//! ```
//!
//! `heights` is a square greyscale PNG (16 bits a pixel for smooth slopes;
//! 8 work too) of n × n heights, n at least 2, its rows along +Z: black is
//! `low`, white is `high`. `holes` (optional) is one of the same size,
//! white where there is no ground. `layers` (up to 8, optional) are the
//! ground textures, each repeating every `size` world units (moved about so
//! nobody sees it, but for a layer with `"pattern": true`), and `weights`
//! are RGBA PNGs over the whole terrain saying how much of each layer shows
//! where (red, green, blue and alpha of the first image are layers 0 to 3,
//! of the second 4 to 7), the outermost pixels on its edges. A layer's
//! `rule` is where it shows by itself: whoever changes the heights lays the
//! weights out again by it, except where `painted`, a greyscale PNG of
//! their size, says they were painted by hand. What a layer is made of for
//! a shot or a step ([`Ctx::surface`](crate::ctx::Ctx::surface)) is its
//! `"surface"`, or else the name of its texture: `grass.png` is `"grass"`.
//! Without layers the ground is
//! drawn in one plain color. Names are relative to the file.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use glam::{Vec2, Vec3};
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

use super::terrain_map::{Changes, Side, TerrainLayer};
use super::{
    LargeTerrain, Material, MaterialDesc, ShadowMesh, TerrainMap, TerrainMaterialDesc, TextureArray, TextureKind,
};
use crate::camera::RenderLayers;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::error::Error;
use crate::hierarchy::{Disabled, Hidden};

/// The format name a terrain file has.
pub(crate) const TERRAIN_FORMAT: &str = "ponko-terrain";

fn version() -> u32 {
    1
}

fn roughness() -> f32 {
    0.9
}

/// A terrain file's JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerrainJson {
    pub format: String,
    #[serde(default = "version")]
    pub version: u32,
    pub size: f32,
    pub heights: String,
    #[serde(default)]
    pub low: f32,
    pub high: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holes: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TerrainLayer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub painted: Option<String>,
    #[serde(default = "roughness")]
    pub roughness: f32,
}

/// Ground from a terrain file (`"format": "ponko-terrain"`): its corner is
/// where the entity's [`d3::Transform`](crate::d3::Transform) is.
///
/// The ground comes with the component however that arrives: from a scene,
/// a prefab, JSON or [`spawn`](Self::spawn). It is drawn in more detail
/// where the camera is near, so it can be kilometres wide, and lies on in
/// ground of the same kind beside it without a seam. A
/// [`TerrainCollider`](crate::d3::TerrainCollider) on the entity makes it
/// solid. [`Ctx::terrain`] reads its heights and [`Ctx::edit_terrain`]
/// changes them.
///
/// ```json
/// { "Transform3D": { "position": [-32, 0, -32] }, "TerrainFile": { "path": "terrain/hill.json" } }
/// ```
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::terrain::TerrainFile;
/// # fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
/// let hill = TerrainFile::spawn(ctx, "terrain/hill.json", vec3(-32.0, 0.0, -32.0))?;
/// assert_eq!(ctx.world.get::<TerrainFile>(hill).unwrap().path, "terrain/hill.json");
/// ctx.save_scene("levels/one.json")?; // the hill is in it, as its file
/// # Ok(()) }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Component, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct TerrainFile {
    /// The terrain file, an asset name.
    #[field(asset = "terrain")]
    pub path: String,
}

impl TerrainFile {
    /// The ground of terrain file `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }

    /// Spawns an entity with the ground of terrain file `path`, its corner
    /// at `at`. See [Terrain files](https://ponko.dev/guide/terrain.html#ground-from-terrain-files) in the
    /// guide for the format.
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::error::ErrorKind::NotFound) for a file that isn't
    /// there (the terrain file or an image it names), and
    /// [`Decode`](crate::error::ErrorKind::Decode) for one that doesn't read
    /// (the message says what's wrong). Nothing is spawned then.
    pub fn spawn(ctx: &mut Ctx, path: &str, at: Vec3) -> Result<Entity, Error> {
        let e = ctx.world.spawn((Transform3D::at(at), Self::new(path)));
        if let Err(err) = give_tiles(ctx, &[e]) {
            ctx.world.despawn(e);
            return Err(err);
        }
        Ok(e)
    }
}

/// The ground an entity with a [`TerrainFile`] stands for.
struct Ground {
    path: String,
    /// Whose it is; `None` after a load, until an entity asks for it.
    entity: Option<Entity>,
    place: Transform3D,
    map: Arc<RwLock<TerrainMap>>,
    /// Changed since it was read: another load reads the file again.
    changed: bool,
    drawn: Option<LargeTerrain>,
    look: Look,
    #[cfg(feature = "physics3d")]
    solid: Solid,
}

/// What a ground is drawn with.
#[derive(Default)]
struct Look {
    material: Option<Material>,
    weights: Option<TextureArray>,
    pictures: Option<Arc<Pictures>>,
    /// Where the material thinks the ground is.
    corner: Vec2,
}

/// The pictures of some layers, shared by the grounds that have the same.
struct Pictures {
    layers: Vec<(String, Option<String>)>,
    colors: TextureArray,
    normals: Option<TextureArray>,
    /// The color of each from far away.
    from_afar: Vec<Color>,
}

/// The collision mesh made from a ground.
#[cfg(feature = "physics3d")]
#[derive(Default)]
struct Solid {
    /// The ground changed since the mesh was made.
    stale: bool,
    /// The next one, for ground too large to make it while a frame waits.
    building: Option<crate::streaming::Job<crate::d3::CollisionMeshData>>,
    /// Its layers changed since the mesh was told what it is made of.
    repainted: bool,
    /// They did in this frame: a stroke is likely to go on.
    painting: bool,
}

/// Ground up to so many points along a side is made solid again at once.
#[cfg(feature = "physics3d")]
const SOLID_AT_ONCE: usize = 1025;

/// The ground made from terrain files.
#[derive(Default)]
pub(crate) struct FileGrounds {
    list: Vec<Ground>,
    pictures: Vec<Arc<Pictures>>,
    /// The world its entities are in.
    world: Option<(u64, u64)>,
}

pub(crate) fn read_map(map: &RwLock<TerrainMap>) -> RwLockReadGuard<'_, TerrainMap> {
    map.read().unwrap_or_else(PoisonError::into_inner)
}

/// The ground of every terrain file with an entity: where its corner is, and
/// its heights and layers.
pub(super) fn grounds(ctx: &Ctx) -> Vec<(Vec3, RwLockReadGuard<'_, TerrainMap>)> {
    let list = &ctx.gfx.files3d.terrain_files.list;
    let there = list.iter().filter(|g| g.entity.is_some());
    there.map(|g| (g.place.position, read_map(&g.map))).collect()
}

/// Tells the scatters that the ground there, `size` wide, is new, moved or
/// gone.
fn tell_all(ctx: &mut Ctx, corner: Vec3, size: f32) {
    let min = Vec2::new(corner.x, corner.z);
    ctx.gfx
        .files3d
        .scatters
        .ground_changed(crate::camera::Rect { min, max: min + size });
}

fn write_map(map: &RwLock<TerrainMap>) -> RwLockWriteGuard<'_, TerrainMap> {
    map.write().unwrap_or_else(PoisonError::into_inner)
}

/// Terrain files read ahead of a scene load, by path.
#[derive(Default)]
pub(crate) struct Prepared {
    files: HashMap<String, (TerrainMap, Option<Arc<Pictures>>)>,
}

/// The terrain files a scene names that aren't there yet, read with their
/// layers' pictures before the scene replaces the world, so a file that
/// doesn't load stops the load with the world unchanged.
pub(crate) fn prepare_scene(ctx: &mut Ctx, save: &serde_json::Value) -> Result<Prepared, Error> {
    let mut names = Vec::new();
    crate::reflect::asset_names(save, "TerrainFile", "path", &mut names);
    names.sort_unstable();
    names.dedup();
    let mut out = Prepared::default();
    for path in names {
        let grounds = &ctx.gfx.files3d.terrain_files.list;
        if !grounds.iter().any(|g| g.path == path && !g.changed) {
            let read = read_file(ctx, &path)?;
            out.files.insert(path, read);
        }
    }
    Ok(out)
}

/// Reads terrain file `path` and its pictures, which follow the image
/// limits of the source the file came from.
fn read_file(ctx: &mut Ctx, path: &str) -> Result<(TerrainMap, Option<Arc<Pictures>>), Error> {
    let (origin, text) = ctx.assets.read_text(path)?;
    let sources = &ctx.assets.asset_sources;
    let map = sources.image_limits().scope(&origin, || {
        TerrainMap::read(path, &text, &mut |name| {
            sources.find(name)?.into_bytes().map_err(|e| e.with_path(name))
        })
    })?;
    let pictures = load_pictures(ctx, path, map.layers())?;
    Ok((map, pictures))
}

/// The pictures of `layers` of terrain file `path`, those of another ground
/// if it has the same.
fn load_pictures(ctx: &mut Ctx, path: &str, layers: &[TerrainLayer]) -> Result<Option<Arc<Pictures>>, Error> {
    if layers.is_empty() {
        return Ok(None);
    }
    let beside = |name: &String| crate::tilemap::resolve_relative_asset(path, name);
    let names: Vec<(String, Option<String>)> = layers
        .iter()
        .map(|l| (beside(&l.texture), l.normal.as_ref().map(beside)))
        .collect();
    let known = &ctx.gfx.files3d.terrain_files.pictures;
    if let Some(known) = known.iter().find(|p| p.layers == names) {
        return Ok(Some(Arc::clone(known)));
    }
    let colors: Vec<Option<&str>> = names.iter().map(|(color, _)| Some(color.as_str())).collect();
    let (colors, from_afar) = ctx.gfx.load_array_or_flat(&colors, TextureKind::Color)?;
    let normals: Vec<Option<&str>> = names.iter().map(|(_, normal)| normal.as_deref()).collect();
    let normals = match normals.iter().any(Option::is_some) {
        true => match ctx.gfx.load_array_or_flat(&normals, TextureKind::Data) {
            Ok((array, _)) => Some(array),
            Err(e) => {
                ctx.gfx.free(colors);
                return Err(e);
            }
        },
        false => None,
    };
    let made = Arc::new(Pictures {
        layers: names,
        colors,
        normals,
        from_afar,
    });
    ctx.gfx.files3d.terrain_files.pictures.push(Arc::clone(&made));
    Ok(Some(made))
}

/// Frees the pictures no ground has any more.
fn drop_pictures(ctx: &mut Ctx) {
    let mut unused = Vec::new();
    ctx.gfx.files3d.terrain_files.pictures.retain(|p| {
        let used = Arc::strong_count(p) > 1;
        if !used {
            unused.push((p.colors, p.normals));
        }
        used
    });
    for (colors, normals) in unused {
        ctx.gfx.free(colors);
        if let Some(normals) = normals {
            ctx.gfx.free(normals);
        }
    }
}

/// Gives every entity with a [`TerrainFile`] and a 3D transform its ground,
/// after a load, from `prepared` for the files read ahead.
///
/// # Errors
/// The first file that doesn't load; the entities before it have ground.
pub(crate) fn restore_tiles(ctx: &mut Ctx, prepared: Prepared) -> Result<(), Error> {
    find_owners(ctx);
    let wanting = wanting(ctx);
    give(ctx, wanting, prepared).map_err(|(_, e)| e)
}

/// Gives those of `entities` that have a [`TerrainFile`] and a 3D
/// transform their ground: what a prefab spawn, an editor duplicate or undo
/// does after spawning them.
///
/// # Errors
/// The first file that doesn't load, naming it; the caller despawns what
/// it spawned, so no entity is left without its ground.
pub(crate) fn give_tiles(ctx: &mut Ctx, entities: &[Entity]) -> Result<(), Error> {
    find_owners(ctx);
    let mut wanting = Vec::new();
    for &e in entities {
        if let (Some(t), Some(f)) = (ctx.world.get::<Transform3D>(e), ctx.world.get::<TerrainFile>(e))
            && !ctx.gfx.files3d.terrain_files.has(e, &f.path)
        {
            wanting.push((e, *t, f.path.clone()));
        }
    }
    give(ctx, wanting, Prepared::default()).map_err(|(_, e)| e)
}

impl FileGrounds {
    fn of(&self, e: Entity) -> Option<&Ground> {
        self.list.iter().find(|g| g.entity == Some(e))
    }

    fn has(&self, e: Entity, path: &str) -> bool {
        self.of(e).is_some_and(|g| g.path == path)
    }
}

/// Takes the grounds from entities that are gone or have another file now.
fn find_owners(ctx: &mut Ctx) {
    let grounds = &mut ctx.gfx.files3d.terrain_files;
    let replaced = crate::reflect::entities_replaced(&ctx.world, &mut grounds.world);
    for ground in &mut grounds.list {
        let owns = |e: Entity| {
            let file = ctx.world.get::<TerrainFile>(e);
            file.is_some_and(|f| f.path == ground.path) && ctx.world.has::<Transform3D>(e)
        };
        if replaced || !ground.entity.is_some_and(owns) {
            ground.entity = None;
        }
    }
}

/// The entities with a [`TerrainFile`] and a 3D transform but no ground.
fn wanting(ctx: &mut Ctx) -> Vec<(Entity, Transform3D, String)> {
    let grounds = &ctx.gfx.files3d.terrain_files;
    ctx.world
        .query::<(Entity, &Transform3D, &TerrainFile)>()
        .include_disabled()
        .iter()
        .filter(|(e, _, f)| !grounds.has(*e, &f.path))
        .map(|(e, t, f)| (e, *t, f.path.clone()))
        .collect()
}

/// Gives each of `wanting` (entity, place, file) its ground: one that no
/// entity has any more and that wasn't changed since it was read (the one
/// at the same place first), else one from the file (from `prepared` if it
/// was read ahead). A [`TerrainCollider`](crate::d3::TerrainCollider) on
/// the entity without a live mesh, as a scene or prefab loads it, gets the
/// heights.
///
/// # Errors
/// The entity whose file doesn't load and why; the ones before it have ground.
fn give(
    ctx: &mut Ctx,
    wanting: Vec<(Entity, Transform3D, String)>,
    mut prepared: Prepared,
) -> Result<(), (Entity, Error)> {
    if wanting.is_empty() {
        return Ok(());
    }
    for (e, place, path) in wanting {
        let list = &mut ctx.gfx.files3d.terrain_files.list;
        let free = |g: &Ground| g.entity.is_none() && !g.changed && g.path == path;
        let kept = list
            .iter()
            .position(|g| free(g) && g.place == place)
            .or_else(|| list.iter().position(free));
        if let Some(kept) = kept {
            list[kept].entity = Some(e);
        } else {
            let (map, pictures) = match prepared.files.get(&path) {
                Some(read) => read.clone(),
                None => {
                    let read = read_file(ctx, &path)
                        .map_err(|err| (e, err.context(format_args!("terrain file \"{path}\""))))?;
                    prepared.files.insert(path.clone(), read.clone());
                    read
                }
            };
            let mut ground = Ground {
                path,
                entity: Some(e),
                place,
                map: Arc::new(RwLock::new(map)),
                changed: false,
                drawn: None,
                look: Look {
                    pictures,
                    ..Look::default()
                },
                #[cfg(feature = "physics3d")]
                solid: Solid::default(),
            };
            paint(ctx, &mut ground).map_err(|err| (e, err))?;
            let size = read_map(&ground.map).size();
            tell_all(ctx, place.position, size);
            ctx.gfx.files3d.terrain_files.list.push(ground);
        }
        #[cfg(feature = "physics3d")]
        make_solid(ctx, e);
    }
    drop(prepared);
    clean(ctx);
    meet(ctx);
    Ok(())
}

/// Frees the grounds without an entity.
fn clean(ctx: &mut Ctx) {
    let mut grounds = std::mem::take(&mut ctx.gfx.files3d.terrain_files.list);
    for ground in grounds.extract_if(.., |g| g.entity.is_none()) {
        let size = read_map(&ground.map).size();
        tell_all(ctx, ground.place.position, size);
        if let Some(mut drawn) = ground.drawn {
            drawn.clear(ctx);
        }
        if let Some(material) = ground.look.material {
            ctx.gfx.free(material);
        }
        if let Some(weights) = ground.look.weights {
            ctx.gfx.free(weights);
        }
    }
    ctx.gfx.files3d.terrain_files.list = grounds;
    drop_pictures(ctx);
}

/// The color of a terrain without layers: a meadow, not the glaring white
/// of a thing without a material.
const BARE_GROUND: Color = Color::hex(0x7A8F5E);

/// Makes the material of `ground` anew from its pictures and weights.
fn paint(ctx: &mut Ctx, ground: &mut Ground) -> Result<(), Error> {
    let look = &mut ground.look;
    let map = read_map(&ground.map);
    let desc = if let Some(pictures) = &look.pictures {
        let side = map.weight_side() as u32;
        let images: Vec<&[u8]> = map.weight_images().iter().map(Vec::as_slice).collect();
        let weights = ctx
            .gfx
            .try_create_texture_array(side, side, &images, TextureKind::Data)?;
        if let Some(old) = look.weights.replace(weights) {
            ctx.gfx.free(old);
        }
        look.corner = Vec2::new(ground.place.position.x, ground.place.position.z);
        let desc = terrain_desc(&map, pictures, weights, look.corner);
        ctx.gfx.terrain_material_desc(&desc)?
    } else {
        if let Some(old) = look.weights.take() {
            ctx.gfx.free(old);
        }
        MaterialDesc::color(BARE_GROUND).with_roughness(map.roughness())
    };
    match look.material.filter(|m| ctx.gfx.is_live(*m)) {
        Some(material) => ctx.gfx.update_material(material, desc),
        None => look.material = Some(ctx.gfx.create_material(desc)),
    }
    Ok(())
}

/// The terrain material of `map` with its corner at `corner`. The outermost
/// weights lie on the edges, so two grounds side by side have the same there.
fn terrain_desc(map: &TerrainMap, pictures: &Pictures, weights: TextureArray, corner: Vec2) -> TerrainMaterialDesc {
    let mut layer_size = [4.0; super::terrain::TERRAIN_LAYERS];
    let mut varied = [false; super::terrain::TERRAIN_LAYERS];
    for (i, layer) in map.layers().iter().enumerate() {
        layer_size[i] = layer.size;
        varied[i] = !layer.pattern;
    }
    let side = map.weight_side().max(2) as f32;
    let pixel = map.size() / (side - 1.0);
    TerrainMaterialDesc::new(
        pictures.colors,
        weights,
        corner - Vec2::splat(pixel * 0.5),
        Vec2::splat(pixel * side),
    )
    .with_normals(pictures.normals)
    .with_layer_size(layer_size)
    .with_varied(varied)
    .with_roughness(map.roughness())
    // A level's rain wets it and snow stays on it, as on what grows there.
    .with_weathering(1.0)
}

/// Gives the [`TerrainCollider`](crate::d3::TerrainCollider) of `e` the
/// heights of its ground if it has no live mesh.
#[cfg(feature = "physics3d")]
fn make_solid(ctx: &mut Ctx, e: Entity) {
    let Some(collider) = ctx.world.get::<crate::d3::TerrainCollider>(e).copied() else {
        return;
    };
    if ctx.physics3d.is_live(collider.mesh) {
        return;
    }
    let Some(ground) = ctx.gfx.files3d.terrain_files.of(e) else {
        return;
    };
    let mesh = ctx.physics3d.add_mesh(&collision(&ground.map));
    if let Some(c) = ctx.world.get_mut::<crate::d3::TerrainCollider>(e) {
        c.mesh = mesh;
    }
}

/// The collision mesh of `map`, read a few rows at a time: the game may
/// want to change it meanwhile.
#[cfg(feature = "physics3d")]
fn collision(map: &RwLock<TerrainMap>) -> crate::d3::CollisionMeshData {
    const ROWS: usize = 128;
    let (n, size) = {
        let map = read_map(map);
        (map.points(), map.size())
    };
    let mut heights = Vec::with_capacity(n * n);
    for from in (0..n).step_by(ROWS) {
        heights.extend(read_map(map).world_heights(from..(from + ROWS).min(n)));
    }
    crate::d3::CollisionMeshData::heightfield(&heights, size).made_of(surfaces(map))
}

/// What the layers of `map` are made of, where each shows.
#[cfg(feature = "physics3d")]
fn surfaces(map: &RwLock<TerrainMap>) -> crate::d3::Surfaces {
    const ROWS: usize = 128;
    let (layers, side) = {
        let map = read_map(map);
        (
            map.layers().iter().map(TerrainLayer::made_of).collect(),
            map.weight_side(),
        )
    };
    let mut strongest = Vec::with_capacity(side * side);
    for from in (0..side).step_by(ROWS) {
        read_map(map).strongest_layers(from..(from + ROWS).min(side), &mut strongest);
    }
    crate::d3::Surfaces::painted(layers, side as u32, strongest)
}

/// Makes ground that changed solid again.
#[cfg(feature = "physics3d")]
fn follow_solid(ctx: &mut Ctx) {
    for i in 0..ctx.gfx.files3d.terrain_files.list.len() {
        let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
        if !ground.solid.stale && ground.solid.building.is_none() {
            if ground.solid.repainted && !std::mem::take(&mut ground.solid.painting) {
                ground.solid.repainted = false;
                let e = ground.entity;
                let map = Arc::clone(&ground.map);
                if let Some(solid) = e.and_then(|e| ctx.world.get::<crate::d3::TerrainCollider>(e)) {
                    ctx.physics3d.set_surfaces(solid.mesh, surfaces(&map));
                }
            }
            let ground = &ctx.gfx.files3d.terrain_files.list[i];
            // The collider may have come later than the ground.
            if let Some(e) = ground.entity {
                make_solid(ctx, e);
            }
            continue;
        }
        let mesh = ground
            .entity
            .and_then(|e| ctx.world.get::<crate::d3::TerrainCollider>(e))
            .map(|c| c.mesh);
        let Some(mesh) = mesh.filter(|m| ctx.physics3d.is_live(*m)) else {
            ground.solid = Solid::default();
            continue;
        };
        if let Some(job) = &mut ground.solid.building {
            if let Some(data) = job.take() {
                ground.solid.building = None;
                ctx.physics3d.replace_mesh(mesh, &data);
            }
            continue;
        }
        ground.solid.stale = false;
        if read_map(&ground.map).points() <= SOLID_AT_ONCE {
            ctx.physics3d.replace_mesh(mesh, &collision(&ground.map));
        } else {
            let map = Arc::clone(&ground.map);
            ground.solid.building = Some(crate::streaming::Job::spawn(move || collision(&map)));
        }
    }
}

/// Lets grounds side by side know each other's heights beyond their edges,
/// so slopes and light run on across them.
fn meet(ctx: &mut Ctx) {
    let list = &ctx.gfx.files3d.terrain_files.list;
    let mut edges = Vec::new();
    for (i, ground) in list.iter().enumerate() {
        let (n, size) = {
            let map = read_map(&ground.map);
            (map.points(), map.size())
        };
        for side in Side::ALL {
            let step = match side {
                Side::West => Vec3::NEG_X,
                Side::East => Vec3::X,
                Side::North => Vec3::NEG_Z,
                Side::South => Vec3::Z,
            };
            let there = ground.place.position + step * size;
            let slack = size / n as f32 * 0.01;
            let next = list.iter().find(|g| {
                let away = g.place.position - there;
                away.x.abs() < slack && away.z.abs() < slack && {
                    let map = read_map(&g.map);
                    map.points() == n && map.size() == size
                }
            });
            let heights = next.map_or(Vec::new(), |next| {
                let across = match side {
                    Side::West => Side::East,
                    Side::East => Side::West,
                    Side::North => Side::South,
                    Side::South => Side::North,
                };
                let up = next.place.position.y - ground.place.position.y;
                read_map(&next.map).inside(across).map(|h| h + up).collect()
            });
            edges.push((i, side, heights));
        }
    }
    for (i, side, heights) in edges {
        let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
        let (differs, size, spacing) = {
            let mut map = write_map(&ground.map);
            (map.set_beside(side, heights), map.size(), map.spacing())
        };
        if differs && let Some(mut drawn) = ground.drawn.take() {
            let (mut min, mut max) = (Vec2::ZERO, Vec2::splat(size));
            match side {
                Side::West => max.x = spacing * 0.5,
                Side::East => min.x = size - spacing * 0.5,
                Side::North => max.y = spacing * 0.5,
                Side::South => min.y = size - spacing * 0.5,
            }
            drawn.refresh_now(ctx, min, max);
            ctx.gfx.files3d.terrain_files.list[i].drawn = Some(drawn);
        }
    }
}

/// The step that keeps the ground of terrain files with its entities, run
/// at the start of every frame and before it is drawn: an entity with a
/// [`TerrainFile`] and no ground yet (spawned from JSON, by a mod, by a
/// system) gets it, ground whose entity moved goes there, and what
/// [`Ctx::edit_terrain`] changed is drawn and solid. An entity whose file
/// doesn't load is despawned, with an error naming the file, rather than
/// left without its ground.
pub(crate) fn follow_files(ctx: &mut Ctx) {
    let any = !ctx.gfx.files3d.terrain_files.list.is_empty();
    let mut wants = 0;
    ctx.world
        .query::<(Entity, &Transform3D, &TerrainFile)>()
        .include_disabled()
        .for_each(|(e, _, f)| wants += usize::from(!ctx.gfx.files3d.terrain_files.has(e, &f.path)));
    if any {
        find_owners(ctx);
        if ctx.gfx.files3d.terrain_files.list.iter().any(|g| g.entity.is_none()) && wants == 0 {
            clean(ctx);
            meet(ctx);
        }
    }
    if wants > 0 {
        for one in wanting(ctx) {
            if let Err((e, err)) = give(ctx, vec![one], Prepared::default()) {
                let what = format!("{err} (its entity {} is despawned)", e.to_bits());
                ponko_base::messages::say_plain(ponko_base::messages::Level::Error, None, &what);
                ctx.world.despawn(e);
            }
        }
    }
    if ctx.gfx.files3d.terrain_files.list.is_empty() {
        return;
    }
    let mut met = false;
    for i in 0..ctx.gfx.files3d.terrain_files.list.len() {
        let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
        let changes = write_map(&ground.map).take_changes();
        let place = ground.entity.and_then(|e| ctx.world.get::<Transform3D>(e)).copied();
        let moved = place.filter(|p| *p != ground.place);
        if changes == Changes::default() && moved.is_none() {
            continue;
        }
        // Out of the list, for the context.
        let mut drawn = ground.drawn.take();
        let mut look = std::mem::take(&mut ground.look);
        let (map, path) = (Arc::clone(&ground.map), ground.path.clone());
        let was = ground.place.position;
        if let Some(place) = moved {
            ground.place = place;
        }
        tell_scatters(ctx, &map, &changes, was, place.map_or(was, |p| p.position));
        if let Some(place) = moved {
            met = true;
            if let Some(drawn) = &mut drawn {
                drawn.place_at(ctx, place);
            }
        }
        met |= follow_changes(ctx, &map, &path, changes, &mut drawn, &mut look);
        if let Some(e) = ctx.gfx.files3d.terrain_files.list[i].entity {
            let map = read_map(&map);
            super::grass::ground_changed(&mut ctx.gfx.files3d.grass, e, &map, changes);
        }
        let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
        (ground.drawn, ground.look) = (drawn, look);
        #[cfg(feature = "physics3d")]
        {
            ground.solid.stale |= !changes.ground.is_empty();
            ground.solid.painting = changes.layers || !changes.weights.is_empty();
            ground.solid.repainted |= ground.solid.painting;
        }
        if changes.layers {
            let mut ground = ctx.gfx.files3d.terrain_files.list.swap_remove(i);
            let painted = paint(ctx, &mut ground);
            let list = &mut ctx.gfx.files3d.terrain_files.list;
            list.push(ground);
            let last = list.len() - 1;
            list.swap(i, last);
            if let Err(e) = painted {
                ponko_base::messages::say_plain(ponko_base::messages::Level::Error, None, &e.to_string());
            }
            drop_pictures(ctx);
        } else if moved.is_some() {
            move_paint(ctx, i);
        }
    }
    if met {
        meet(ctx);
    }
    #[cfg(feature = "physics3d")]
    follow_solid(ctx);
}

/// Tells the scatters what of `map`, that was at `was` and is at `corner`,
/// they stand on changed.
fn tell_scatters(ctx: &mut Ctx, map: &RwLock<TerrainMap>, changes: &Changes, was: Vec3, corner: Vec3) {
    let map = read_map(map);
    if was != corner || changes.layers {
        tell_all(ctx, was, map.size());
        tell_all(ctx, corner, map.size());
        return;
    }
    let min = Vec2::new(corner.x, corner.z);
    let pixel = map.size() / map.weight_side().max(2).saturating_sub(1) as f32;
    for (rect, spacing) in [(changes.ground, map.spacing()), (changes.weights, pixel)] {
        if !rect.is_empty() {
            // Slopes and the soft edges of the paint reach one point further.
            let at = |x: usize, z: usize| Vec2::new(x as f32, z as f32) * spacing;
            ctx.gfx.files3d.scatters.ground_changed(crate::camera::Rect {
                min: min + at(rect.x0, rect.z0) - 2.0 * spacing,
                max: min + at(rect.x1, rect.z1) + spacing,
            });
        }
    }
}

/// Shows `changes` of `map`. Whether its edges may have changed.
fn follow_changes(
    ctx: &mut Ctx,
    map: &RwLock<TerrainMap>,
    path: &str,
    changes: Changes,
    drawn: &mut Option<LargeTerrain>,
    look: &mut Look,
) -> bool {
    let (rect, n) = (changes.ground, read_map(map).points());
    if !rect.is_empty()
        && let Some(ground) = drawn
    {
        if rect.len() * 4 > n * n {
            // Most of it, or another size: from the start.
            ground.clear(ctx);
            *drawn = None;
        } else {
            let spacing = read_map(map).spacing();
            let at = |x: usize, z: usize| Vec2::new(x as f32, z as f32) * spacing;
            // Slopes reach one point further.
            let rect = rect.grown(1);
            ground.refresh_now(ctx, at(rect.x0, rect.z0), at(rect.x1, rect.z1));
        }
    }
    if changes.layers {
        let layers = read_map(map).layers().to_vec();
        match load_pictures(ctx, path, &layers) {
            Ok(pictures) => look.pictures = pictures,
            Err(e) => {
                let what = format!("terrain file \"{path}\": {e}");
                ponko_base::messages::say_plain(ponko_base::messages::Level::Error, None, &what);
            }
        }
    } else if !changes.weights.is_empty()
        && let Some(weights) = look.weights
    {
        let map = read_map(map);
        let rect = changes.weights;
        let images: Vec<Vec<u8>> = (0..map.weight_images().len())
            .map(|i| map.weight_pixels(i, rect))
            .collect();
        let images: Vec<&[u8]> = images.iter().map(Vec::as_slice).collect();
        let at = [rect.x0 as u32, rect.z0 as u32];
        let size = [(rect.x1 - rect.x0) as u32, (rect.z1 - rect.z0) as u32];
        // Within it: the array has the map's weight side.
        let _ = ctx.gfx.try_update_texture_array(weights, at, size, &images);
    }
    !rect.is_empty() && (rect.x0 <= 1 || rect.z0 <= 1 || rect.x1 + 1 >= n || rect.z1 + 1 >= n)
}

/// Tells the material of ground `i` where its corner is now.
fn move_paint(ctx: &mut Ctx, i: usize) {
    let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
    let corner = Vec2::new(ground.place.position.x, ground.place.position.z);
    if std::mem::replace(&mut ground.look.corner, corner) == corner {
        return;
    }
    let look = &ground.look;
    let (Some(material), Some(pictures), Some(weights)) = (look.material, &look.pictures, look.weights) else {
        return;
    };
    let desc = terrain_desc(&read_map(&ground.map), pictures, weights, corner);
    // Valid when it was made, and only the corner is another.
    if ctx.gfx.is_live(material)
        && let Ok(desc) = ctx.gfx.terrain_material_desc(&desc)
    {
        ctx.gfx.update_material(material, desc);
    }
}

/// Picks and builds what is drawn of the ground of terrain files, for the
/// cameras of this frame.
pub(crate) fn draw_files(ctx: &mut Ctx) {
    if ctx.gfx.files3d.terrain_files.list.is_empty() || ctx.gfx.renderer.is_none() {
        return;
    }
    let scene = &ctx.scene3d;
    let mut cameras = vec![scene.camera];
    cameras.extend(scene.views.iter().map(|v| v.camera));
    cameras.extend(scene.passes.target_cameras.iter().map(super::TargetCamera::eye));
    for i in 0..ctx.gfx.files3d.terrain_files.list.len() {
        let ground = &mut ctx.gfx.files3d.terrain_files.list[i];
        let (mut drawn, place) = (ground.drawn.take(), ground.place);
        let Some(e) = ground.entity else { continue };
        let Some(material) = ground.look.material else { continue };
        if ctx.world.has::<Disabled>(e) || ctx.world.has::<Hidden>(e) {
            if let Some(mut drawn) = drawn {
                drawn.clear(ctx);
            }
            continue;
        }
        let map = Arc::clone(&ground.map);
        let layers = ctx.world.get::<RenderLayers>(e).copied().unwrap_or_default();
        let shadows = ctx.world.get::<ShadowMesh>(e).is_none_or(|s| s.0.is_some());
        let terrain = drawn.get_or_insert_with(|| LargeTerrain::of_map(&map, material, place));
        terrain.set_look(ctx, layers, shadows);
        terrain.draw_for(ctx, cameras.iter());
        ctx.gfx.files3d.terrain_files.list[i].drawn = drawn;
    }
}

/// The ground of entity `e` for the grass on it: where its corner is, its
/// map, and the colors of its layers from far away.
pub(crate) fn ground_of(ctx: &Ctx, e: Entity) -> Option<(Vec3, Arc<RwLock<TerrainMap>>, Vec<Color>)> {
    let ground = ctx.gfx.files3d.terrain_files.of(e)?;
    let colors = ground
        .look
        .pictures
        .as_ref()
        .map_or(Vec::new(), |p| p.from_afar.clone());
    Some((ground.place.position, Arc::clone(&ground.map), colors))
}

/// How high the ground of terrain files is at a place, if there is any.
pub(crate) fn height_under(ctx: &Ctx, at: Vec2) -> Option<f32> {
    ctx.gfx.files3d.terrain_files.list.iter().find_map(|ground| {
        let corner = ground.place.position;
        let there = at - Vec2::new(corner.x, corner.z);
        Some(read_map(&ground.map).height_at(there.x, there.y)? + corner.y)
    })
}

/// # Terrain
impl Ctx {
    /// The heights and layers of the ground of `entity`, one with a
    /// [`TerrainFile`]; `None` for others, and until the ground is there.
    /// Places on it count from its corner, where the entity's transform is.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx, hill: Entity, tree: Vec3) -> Option<f32> {
    /// let corner = ctx.world.get::<ponko::d3::Transform>(hill)?.position;
    /// let height = ctx.terrain(hill)?.height_at(tree.x - corner.x, tree.z - corner.z)? + corner.y;
    /// # Some(height) }
    /// ```
    #[must_use]
    pub fn terrain(&self, entity: Entity) -> Option<impl std::ops::Deref<Target = TerrainMap> + '_> {
        self.gfx.files3d.terrain_files.of(entity).map(|g| read_map(&g.map))
    }

    /// Changes the ground of `entity`, one with a [`TerrainFile`], while the
    /// game runs: a crater, a trench, a trodden path. `None`, and nothing
    /// done, for others.
    ///
    /// Only what changed is made again: it is drawn in the next frame, and
    /// a [`TerrainCollider`](crate::d3::TerrainCollider) on the entity
    /// follows with it (a little later on ground of more than 1,025 points
    /// along a side). The file stays as it is, and a save holds only its
    /// name: a game that wants its craters back keeps them itself, for
    /// example as [`patch`](TerrainMap::patch)es.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, hill: Entity) {
    /// // A crater 4 points wide round point (40, 25).
    /// ctx.edit_terrain(hill, |map| {
    ///     for z in 21..=29 {
    ///         for x in 36..=44 {
    ///             let away = vec2(x as f32 - 40.0, z as f32 - 25.0).length() / 4.0;
    ///             map.set_height(x, z, map.height(x, z) - 2.0 * (1.0 - away * away).max(0.0));
    ///         }
    ///     }
    /// });
    /// # }
    /// ```
    pub fn edit_terrain<R>(&mut self, entity: Entity, edit: impl FnOnce(&mut TerrainMap) -> R) -> Option<R> {
        let grounds = &mut self.gfx.files3d.terrain_files.list;
        let ground = grounds.iter_mut().find(|g| g.entity == Some(entity))?;
        ground.changed = true;
        Some(edit(&mut write_map(&ground.map)))
    }

    /// How high the ground of the [`TerrainFile`]s lies at `(x, z)` in the
    /// world: the highest where several lie over each other, `None` where
    /// there is none.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, tree: Entity) {
    /// if let Some(t) = ctx.world.get::<ponko::d3::Transform>(tree).copied()
    ///     && let Some(ground) = ctx.terrain_height(t.position.x, t.position.z)
    /// {
    ///     ctx.world.get_mut::<ponko::d3::Transform>(tree).unwrap().position.y = ground;
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn terrain_height(&self, x: f32, z: f32) -> Option<f32> {
        let grounds = self.gfx.files3d.terrain_files.list.iter();
        grounds
            .filter(|g| g.entity.is_some())
            .filter_map(|g| {
                let corner = g.place.position;
                Some(read_map(&g.map).height_at(x - corner.x, z - corner.z)? + corner.y)
            })
            .reduce(f32::max)
    }

    /// Reads terrain file `path` and its pictures again, because they
    /// changed on the disk, and puts them in place of the ground made from
    /// them.
    ///
    /// # Errors
    /// Says which file doesn't read and why. The ground stays as it was then.
    pub fn reload_terrain(&mut self, path: &str) -> Result<(), Error> {
        let (map, _) = read_file(self, path)?;
        for ground in &mut self.gfx.files3d.terrain_files.list {
            if ground.path == path {
                write_map(&ground.map).take_from(&map, map.all(), map.all_weights());
                ground.changed = false;
            }
        }
        Ok(())
    }
}

impl TerrainJson {
    /// Says what's wrong, if anything.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.format != TERRAIN_FORMAT {
            return Err(format!(
                "\"format\" must be \"{TERRAIN_FORMAT}\" (got \"{}\")",
                self.format
            ));
        }
        if self.version != 1 {
            return Err(format!(
                "terrain file version {} is newer than this engine reads (1)",
                self.version
            ));
        }
        if !(self.size > 0.0 && self.size.is_finite()) {
            return Err(format!("\"size\" must be above 0 (got {})", self.size));
        }
        if !(self.low.is_finite() && self.high.is_finite() && self.high > self.low) {
            return Err(format!(
                "\"high\" must be above \"low\" (got {} and {})",
                self.high, self.low
            ));
        }
        if self.layers.len() > super::terrain::TERRAIN_LAYERS {
            return Err(format!(
                "at most {} layers (got {})",
                super::terrain::TERRAIN_LAYERS,
                self.layers.len()
            ));
        }
        if let Some(bad) = self.layers.iter().find(|l| !(l.size > 0.0 && l.size.is_finite())) {
            return Err(format!(
                "layer \"{}\": \"size\" must be above 0 (got {})",
                bad.texture, bad.size
            ));
        }
        let needed = self.layers.len().div_ceil(4);
        if self.weights.len() != needed {
            return Err(format!(
                "{} layers need {needed} weight image(s), 4 layers each (got {})",
                self.layers.len(),
                self.weights.len()
            ));
        }
        if !(0.0..=1.0).contains(&self.roughness) {
            return Err(format!("\"roughness\" goes from 0 to 1 (got {})", self.roughness));
        }
        self.check_rules()
    }
}

/// A greyscale PNG's pixels as 16-bit values (8-bit ones scaled up).
pub(crate) fn decode_grey16(bytes: &[u8]) -> Result<(u32, u32, Vec<u16>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let size = reader.output_buffer_size().ok_or("the PNG is too large")?;
    let mut buf = vec![0; size];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("the PNG doesn't decode: {e}"))?;
    let (color, depth) = (frame.color_type, frame.bit_depth);
    let channels = match color {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        _ => return Err(format!("terrain heights must be a greyscale PNG (got {color:?})")),
    };
    let pixels = (frame.width * frame.height) as usize;
    let values = match depth {
        png::BitDepth::Sixteen => (0..pixels)
            .map(|i| u16::from_be_bytes([buf[i * 2 * channels], buf[i * 2 * channels + 1]]))
            .collect(),
        png::BitDepth::Eight => (0..pixels).map(|i| u16::from(buf[i * channels]) * 257).collect(),
        other => return Err(format!("terrain heights must be 8 or 16 bits a pixel (got {other:?})")),
    };
    Ok((frame.width, frame.height, values))
}

#[cfg(test)]
mod tests {
    use super::super::terrain_map::encode_grey16;
    use super::*;

    #[test]
    fn heights_survive_a_round_trip_through_a_16_bit_png() {
        let heights: Vec<u16> = (0..9).map(|i| i * 8000).collect();
        let png = encode_grey16(3, &heights);
        assert_eq!(decode_grey16(&png).unwrap(), (3, 3, heights));
    }

    #[test]
    fn a_terrain_file_says_what_is_wrong_with_it() {
        let json =
            |extra: &str| format!(r#"{{"format": "ponko-terrain", "size": 8, "heights": "h.png", "high": 1{extra}}}"#);
        let png = encode_grey16(2, &[0, 0, 0, 65535]);
        let mut read = |_: &str| Ok(png.clone());
        let ok = TerrainMap::read("t.json", &json(""), &mut read).unwrap();
        assert_eq!(ok.world_heights(0..2).collect::<Vec<_>>(), vec![0.0, 0.0, 0.0, 1.0]);
        let bad = TerrainMap::read("t.json", &json(r#", "layers": [{"texture": "g.png"}]"#), &mut read).unwrap_err();
        assert!(bad.message().contains("need 1 weight image"), "{bad}");
        let bad = TerrainMap::read("t.json", &json(r#", "low": 2"#), &mut read).unwrap_err();
        assert!(bad.message().contains("above \"low\""), "{bad}");
    }
}
