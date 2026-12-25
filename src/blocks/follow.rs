//! Keeps what is drawn and solid of the block maps as their cells are.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{IVec3, Vec3};
use ponko_ecs::{Entity, World};

use super::build::{Built, build};
use super::pieces::{SIDES, Set, grey_material};
use super::{BlockMap, BlockPart, Cells, Chunk, SIDE, VOLUME};
use crate::camera::RenderLayers;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::hierarchy::{Disabled, Hidden};
use crate::reflect::NotSaved;
use crate::three::{Material, Mesh, MeshData, Model, Owned};

/// What a part was built from: its cells, and those at the sides of the parts
/// around it.
type Key = [u64; 7];

/// What is known of the cells of a part.
#[derive(Clone, Copy)]
struct Known {
    stamp: u64,
    whole: u64,
    /// Only the cells at each side.
    sides: [u64; 6],
}

struct Part {
    key: Key,
    entity: Option<Entity>,
    mesh: Option<Mesh>,
    #[cfg(feature = "physics3d")]
    solid: Option<crate::d3::CollisionMesh>,
    /// What is solid of it, from its corner on.
    surface: (Vec<Vec3>, Vec<[u32; 3]>),
    /// The blocks that are models of their own.
    models: Vec<(Entity, Transform3D)>,
}

/// What is the same for all parts of a map.
#[derive(Clone, PartialEq)]
struct Look {
    at: Transform3D,
    layers: RenderLayers,
    hidden: Option<Hidden>,
    disabled: Option<Disabled>,
}

struct Placed {
    set: String,
    /// The material files of the walls, floors and slopes.
    materials: [String; 3],
    size: Vec3,
    solid: bool,
    look: Look,
    /// Of the blocks, and of the floors.
    layers: [Layer; 2],
    owned: Owned,
}

#[derive(Default)]
struct Layer {
    known: HashMap<[i32; 3], Known>,
    parts: HashMap<[i32; 3], Part>,
}

/// The block maps of a game, as they are drawn and solid.
#[derive(Default)]
pub(crate) struct BlockMaps {
    maps: HashMap<Entity, Placed>,
    /// By the file and the size of a cell.
    sets: HashMap<(String, [u32; 3]), Set>,
    grey: Option<Material>,
}

fn mix(a: u64, b: u64) -> u64 {
    (a.rotate_left(5) ^ b).wrapping_mul(0x517c_c1b7_2722_0a95)
}

fn known(chunk: &Chunk, names: &[u64]) -> Known {
    let mut all = Known {
        stamp: chunk.stamp,
        whole: 0,
        sides: [0; 6],
    };
    let last = SIDE as usize - 1;
    for slot in (0..VOLUME).filter(|slot| chunk.cells[*slot] != 0) {
        let value = chunk.cells[slot] - 1;
        let one = mix(names[(value / 4) as usize], u64::from(value % 4) << 32 | slot as u64);
        all.whole = mix(all.whole, one);
        let side = SIDE as usize;
        let at = [slot % side, slot / (side * side), slot / side % side];
        for (axis, at) in at.into_iter().enumerate() {
            if at == last {
                all.sides[2 * axis] = mix(all.sides[2 * axis], one);
            }
            if at == 0 {
                all.sides[2 * axis + 1] = mix(all.sides[2 * axis + 1], one);
            }
        }
    }
    all
}

/// The world was replaced by another: what was made for the maps went with
/// it, but for the meshes.
pub(crate) fn forget(ctx: &mut Ctx) {
    for (_, map) in std::mem::take(&mut ctx.block_maps.maps) {
        for part in map.into_parts() {
            free(ctx, part, false);
        }
    }
}

fn free(ctx: &mut Ctx, part: Part, entities: bool) {
    if entities {
        for e in part.entity.into_iter().chain(part.models.iter().map(|(e, _)| *e)) {
            ctx.world.despawn(e);
        }
    }
    if let Some(mesh) = part.mesh {
        ctx.gfx.free(mesh);
    }
    #[cfg(feature = "physics3d")]
    if let Some(solid) = part.solid {
        ctx.physics3d.free(solid);
    }
}

impl Placed {
    /// Whether what is there is what `map` says, but for where it is.
    fn shows(&self, map: &BlockMap) -> bool {
        let same = |(layer, cells): (&Layer, &Cells)| {
            let known =
                |(at, chunk): (&[i32; 3], &Arc<Chunk>)| layer.known.get(at).is_some_and(|k| k.stamp == chunk.stamp);
            layer.known.len() == cells.chunks.len() && cells.chunks.iter().all(known)
        };
        self.made_as(map) && self.layers.iter().zip(map.layers()).all(same)
    }

    fn into_parts(self) -> impl Iterator<Item = Part> {
        self.layers.into_iter().flat_map(|layer| layer.parts.into_values())
    }

    /// Has all of it be built again.
    fn doubt(&mut self) {
        for layer in &mut self.layers {
            layer.known.clear();
            layer.parts.values_mut().for_each(|part| part.key = [0; 7]);
        }
    }

    /// Whether its parts are made of the same blocks.
    fn made_as(&self, map: &BlockMap) -> bool {
        self.set == map.set
            && self.materials == map.materials()
            && self.size == map.cell_size()
            && self.solid == map.solid
    }
}

/// A map, and what else its parts have from its entity.
type Seen<'a> = (
    Entity,
    &'a Transform3D,
    &'a BlockMap,
    Option<&'a RenderLayers>,
    Option<&'a Hidden>,
    Option<&'a Disabled>,
);

fn look((_, at, _, layers, hidden, disabled): Seen<'_>) -> Look {
    Look {
        at: *at,
        layers: layers.copied().unwrap_or_default(),
        hidden: hidden.copied(),
        disabled: disabled.copied(),
    }
}

/// Has every [`BlockMap`] be drawn and solid as it is now. It runs at the
/// start of a frame and before the systems of a tick; where nothing changed
/// it only looks.
pub(crate) fn follow(ctx: &mut Ctx) {
    let mut all = std::mem::take(&mut ctx.block_maps);
    // What a load or a rollback took away, and models that changed on disk.
    for file in &ctx.assets.reloaded_files {
        let file = crate::assets::parts::file(file);
        all.sets.retain(|(set, _), _| set != file);
        for map in all.maps.values_mut().filter(|map| map.set == file) {
            map.doubt();
        }
    }
    for map in all.maps.values_mut() {
        if map.owned.replaced(&mut ctx.world) {
            for layer in std::mem::take(&mut map.layers) {
                layer.parts.into_values().for_each(|part| free(ctx, part, false));
            }
        }
    }
    let (mut count, mut same) = (0, true);
    let maps = &all.maps;
    let mut query = ctx.world.query::<Seen<'_>>().include_disabled();
    query.for_each(|seen| {
        count += 1;
        same = same
            && maps
                .get(&seen.0)
                .is_some_and(|p| p.shows(seen.2) && p.look == look(seen));
    });
    if !same || count != maps.len() {
        // A copy shares its cells with the map in the world.
        let mut there: Vec<(Entity, BlockMap, Look)> = Vec::with_capacity(count);
        query.for_each(|seen| there.push((seen.0, seen.2.clone(), look(seen))));
        catch_up(ctx, &mut all, there);
    }
    ctx.block_maps = all;
}

/// Makes what is drawn and solid of the maps `there`, and takes away what is
/// of others.
fn catch_up(ctx: &mut Ctx, all: &mut BlockMaps, there: Vec<(Entity, BlockMap, Look)>) {
    let mut gone: Vec<Entity> = all.maps.keys().copied().collect();
    gone.retain(|e| !there.iter().any(|(there, ..)| there == e));
    // In the same order on every machine: they are taken from a map.
    gone.sort_unstable_by_key(|e| e.to_bits());
    for e in gone {
        for part in all.maps.remove(&e).into_iter().flat_map(Placed::into_parts) {
            free(ctx, part, true);
        }
    }
    for (e, map, look) in there {
        let mut placed = all.maps.remove(&e);
        if let Some(old) = placed.take_if(|old| !old.made_as(&map)) {
            for part in old.into_parts() {
                free(ctx, part, true);
            }
        }
        let mut placed = placed.unwrap_or_else(|| Placed {
            set: map.set.clone(),
            materials: map.materials().map(str::to_string),
            size: map.cell_size(),
            solid: map.solid,
            look: look.clone(),
            layers: Default::default(),
            owned: Owned::new(),
        });
        if placed.look != look {
            for (at, part) in placed.layers.iter().flat_map(|layer| &layer.parts) {
                let whole = part.entity.map(|e| (e, corner(*at, placed.size)));
                for (e, local) in whole.into_iter().chain(part.models.iter().copied()) {
                    dress(&mut ctx.world, e, &look, local);
                }
            }
            placed.owned.changed(&mut ctx.world);
            placed.look = look;
        }
        if !placed.shows(&map) {
            renew(ctx, all, &mut placed, &map, e);
        }
        all.maps.insert(e, placed);
    }
}

/// # Block maps
///
/// For tools that build with [`BlockMap`]s.
impl Ctx {
    /// What is solid of the [`BlockMap`] on `map`, in the map's own space:
    /// positions and triangles, with whole sides joined. To find what a ray
    /// hits without physics, or to draw around it. `None` if it has none.
    pub fn block_map_surface(&mut self, map: Entity) -> Option<MeshData> {
        follow(self);
        let placed = self.block_maps.maps.get(&map)?;
        let mut parts: Vec<_> = placed.layers.iter().flat_map(|layer| &layer.parts).collect();
        parts.sort_unstable_by_key(|(at, _)| **at);
        let mut all = MeshData::default();
        for (at, part) in parts {
            let first = all.positions.len() as u32;
            let by = corner(*at, placed.size).position;
            all.positions.extend(part.surface.0.iter().map(|p| *p + by));
            all.indices.extend(part.surface.1.iter().flatten().map(|i| i + first));
        }
        (!all.indices.is_empty()).then_some(all)
    }

    /// How block `name` looks that isn't turned, for a cell of `size`, around
    /// the middle of its lower side: that of model file `set`, or the grey
    /// one. For a palette, and for showing what a click would build.
    pub fn block_shape(&mut self, set: &str, name: &str, size: Vec3) -> MeshData {
        let mut all = std::mem::take(&mut self.block_maps);
        let shape = set_of(self, &mut all, set, size).piece(self, name, 0).shape();
        self.block_maps = all;
        shape
    }
}

/// The blocks of `file` for cells of `size`.
fn set_of<'a>(ctx: &Ctx, all: &'a mut BlockMaps, file: &str, size: Vec3) -> &'a mut Set {
    let which = (file.to_string(), size.to_array().map(f32::to_bits));
    all.sets.entry(which).or_insert_with(|| {
        let (set, error) = Set::new(ctx, file, size);
        if let Some(e) = error {
            ponko_base::say!(Error, "error: {e}");
        }
        set
    })
}

/// Where a part is in its map.
fn corner(at: [i32; 3], size: Vec3) -> Transform3D {
    Transform3D::at((IVec3::from_array(at) * SIDE).as_vec3() * size)
}

/// Puts what the map has on the entity `e` of it.
fn dress(world: &mut World, e: Entity, look: &Look, local: Transform3D) {
    fn put<T: ponko_ecs::Component>(world: &mut World, e: Entity, value: Option<T>) {
        match value {
            Some(value) => {
                world.insert(e, value);
            }
            None => {
                world.remove::<T>(e);
            }
        }
    }
    world.insert(e, look.at.to_world(&local));
    world.insert(e, look.layers);
    put(world, e, look.hidden);
    put(world, e, look.disabled);
}

/// Builds the parts of `map` again whose cells, or those next to them,
/// changed.
fn renew(ctx: &mut Ctx, all: &mut BlockMaps, placed: &mut Placed, map: &BlockMap, e: Entity) {
    let mut layers = std::mem::take(&mut placed.layers);
    let [walls, floor, slopes] = map.materials().map(|file| material(ctx, all, file));
    let of_layers = [[walls, slopes], [floor, floor]];
    for ((layer, cells), materials) in layers.iter_mut().zip(map.layers()).zip(of_layers) {
        renew_layer(ctx, all, placed, layer, (e, map, cells), materials);
    }
    placed.layers = layers;
    placed.owned.changed(&mut ctx.world);
}

/// The material of `file`, or the grey one without a file or with one that
/// can't be read.
fn material(ctx: &mut Ctx, all: &mut BlockMaps, file: &str) -> Material {
    if !file.is_empty() {
        match ctx.gfx.file_material(file) {
            Ok(material) => return material,
            Err(e) => ponko_base::say!(Error, "error: {e}"),
        }
    }
    match all.grey.filter(|m| ctx.gfx.is_live(*m)) {
        Some(grey) => grey,
        None => *all.grey.insert(grey_material(ctx)),
    }
}

fn renew_layer(
    ctx: &mut Ctx,
    all: &mut BlockMaps,
    placed: &Placed,
    layer: &mut Layer,
    (e, map, cells): (Entity, &BlockMap, &Cells),
    materials: [Material; 2],
) {
    use std::hash::{Hash, Hasher};
    let names: Vec<u64> = cells
        .kinds
        .iter()
        .map(|name| {
            let mut hash = std::hash::DefaultHasher::new();
            name.hash(&mut hash);
            hash.finish()
        })
        .collect();
    let was = std::mem::take(&mut layer.known);
    for (at, chunk) in &cells.chunks {
        let same = was.get(at).filter(|k| k.stamp == chunk.stamp).copied();
        layer.known.insert(*at, same.unwrap_or_else(|| known(chunk, &names)));
    }
    let key_of = |at: [i32; 3]| {
        let mut key = [layer.known[&at].whole; 7];
        for (side, n) in SIDES.iter().enumerate() {
            let next = IVec3::from_array(at) + n.as_ivec3();
            key[side + 1] = layer.known.get(&next.to_array()).map_or(0, |k| k.sides[side ^ 1]);
        }
        key
    };
    let mut todo: Vec<([i32; 3], Key)> = cells.chunks.keys().map(|at| (*at, key_of(*at))).collect();
    todo.retain(|(at, key)| layer.parts.get(at).is_none_or(|part| part.key != *key));
    let mut empty: Vec<[i32; 3]> = layer.parts.keys().copied().collect();
    empty.retain(|at| !cells.chunks.contains_key(at));
    empty.sort_unstable();
    for at in empty {
        if let Some(part) = layer.parts.remove(&at) {
            free(ctx, part, true);
        }
    }
    if todo.is_empty() {
        return;
    }
    let set = set_of(ctx, all, &map.set, placed.size);
    let mut used: Vec<u32> = Vec::new();
    for (at, _) in &todo {
        // The blocks next to them count too.
        let around = SIDES.iter().map(|n| IVec3::from_array(*at) + n.as_ivec3());
        for at in around.chain([IVec3::from_array(*at)]) {
            if let Some(chunk) = cells.chunks.get(&at.to_array()) {
                used.extend(chunk.cells.iter().filter(|v| **v != 0));
                used.sort_unstable();
                used.dedup();
            }
        }
    }
    let pieces = used
        .into_iter()
        .filter_map(|value| {
            let block = cells.block(value)?;
            Some((value, set.piece(ctx, block.name(), block.turns())))
        })
        .collect();
    for (at, key) in todo {
        let built = build(cells, IVec3::from_array(at), placed.size, &pieces, materials);
        let part = layer.parts.remove(&at);
        let part = show(
            ctx,
            part,
            built,
            key,
            (e, &placed.look, corner(at, placed.size), map.solid),
        );
        layer.parts.insert(at, part);
    }
}

/// Has a part of the map look and be solid as `built` says.
fn show(
    ctx: &mut Ctx,
    old: Option<Part>,
    built: Built,
    key: Key,
    (map, look, corner, solid): (Entity, &Look, Transform3D, bool),
) -> Part {
    let mut part = old.unwrap_or(Part {
        key,
        entity: None,
        mesh: None,
        #[cfg(feature = "physics3d")]
        solid: None,
        surface: Default::default(),
        models: Vec::new(),
    });
    part.key = key;
    let mark = (NotSaved, BlockPart(map));
    for (e, _) in part.models.drain(..) {
        ctx.world.despawn(e);
    }
    for (mesh, by) in built.models {
        let local = corner.to_world(&by);
        let e = ctx.world.spawn_derived((Model::new(mesh), mark.0, mark.1));
        dress(&mut ctx.world, e, look, local);
        part.models.push((e, local));
    }
    let entity = part.entity.filter(|e| ctx.world.is_alive(*e));
    let entity = entity.unwrap_or_else(|| {
        let e = ctx.world.spawn_derived(mark);
        dress(&mut ctx.world, e, look, corner);
        e
    });
    part.entity = Some(entity);
    if built.parts.is_empty() {
        ctx.world.remove::<Model>(entity);
        if let Some(mesh) = part.mesh.take() {
            ctx.gfx.free(mesh);
        }
    } else {
        let mesh = part.mesh.filter(|m| ctx.gfx.is_live(*m));
        let mesh = ctx.gfx.put_block_mesh(mesh, &built.mesh, &built.parts);
        if part.mesh != Some(mesh) {
            ctx.world.insert(entity, Model::new(mesh));
        }
        part.mesh = Some(mesh);
    }
    #[cfg(feature = "physics3d")]
    {
        use crate::d3::{CollisionMeshData, TerrainCollider};
        let data = solid
            .then(|| CollisionMeshData::trimesh(&built.solid, &built.triangles))
            .flatten();
        match (data, part.solid.filter(|m| ctx.physics3d.is_live(*m))) {
            (Some(data), Some(mesh)) => ctx.physics3d.replace_mesh(mesh, &data),
            (Some(data), None) => {
                let mesh = ctx.physics3d.add_mesh(&data);
                ctx.world.insert(entity, TerrainCollider::new(mesh));
                part.solid = Some(mesh);
            }
            (None, old) => {
                ctx.world.remove::<TerrainCollider>(entity);
                if let Some(mesh) = old {
                    ctx.physics3d.free(mesh);
                }
                part.solid = None;
            }
        }
    }
    #[cfg(not(feature = "physics3d"))]
    let _ = solid;
    part.surface = (built.solid, built.triangles);
    part
}
