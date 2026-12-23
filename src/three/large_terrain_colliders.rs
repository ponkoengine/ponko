//! Physics ground for a [`LargeTerrain`]: heightfield colliders, one per
//! finest-level tile, round the entities with a collider focus.

use std::collections::HashMap;

use glam::{DVec2, Vec3};
use ponko_ecs::Entity;

use super::{Key, LargeTerrain};
use crate::collision::CollisionLayer;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::physics3d_impl::{ColliderFocus, CollisionMesh, CollisionMeshData, SquareColliderFocus, TerrainCollider};
use crate::three::ground_entity::Owned;

/// The surface of the colliders a [`LargeTerrain`] makes with
/// [`LargeTerrain::with_colliders`].
///
/// ```
/// # use ponko::prelude::*;
/// let rough = ponko::terrain::LargeTerrainColliders::default().with_friction(0.9);
/// assert_eq!(rough.restitution, 0.0);
/// ```
///
/// New fields may be added in any release: build one with
/// [`Default`] and the `with_*` methods.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct LargeTerrainColliders {
    /// 0 ice, 1 rubber. Default 0.5.
    pub friction: f32,
    /// Bounciness: 0 none (the default), 1 keeps all its speed.
    pub restitution: f32,
    /// What the ground is: the layer it is on, as a collider's.
    pub layer: CollisionLayer,
}

impl Default for LargeTerrainColliders {
    fn default() -> Self {
        Self {
            friction: 0.5,
            restitution: 0.0,
            layer: CollisionLayer::default(),
        }
    }
}

impl LargeTerrainColliders {
    with_fields! {
        /// Sets [`friction`](Self::friction).
        friction: f32 => with_friction;
        /// Sets [`restitution`](Self::restitution).
        restitution: f32 => with_restitution;
        /// Sets [`layer`](Self::layer): `with_layer("ground".into())`.
        layer: CollisionLayer => with_layer;
    }
}

/// One finest-level tile's collider: its entity, its mesh and the tile
/// whose heights it was made from (the tile itself, or the finest loaded
/// tile over it), with that tile's data stamp.
struct Solid {
    /// `None` after a load or a rollback, until the next update.
    entity: Option<Entity>,
    mesh: CollisionMesh,
    source: Key,
    stamp: u64,
}

fn spawn_solid(
    ctx: &mut Ctx,
    owned: &mut Owned,
    at: Vec3,
    mesh: CollisionMesh,
    surface: &LargeTerrainColliders,
) -> Entity {
    let solid = TerrainCollider::new(mesh)
        .friction(surface.friction)
        .restitution(surface.restitution)
        .layer(surface.layer);
    // The terrain makes it again after a load: not part of a save.
    owned.changed(&mut ctx.world);
    ctx.world
        .spawn_derived((Transform3D::at(at), solid, crate::reflect::NotSaved, owned.mark()))
}

/// A focus on the ground: where (world x, z), how near tiles come in and
/// how far they stay, and whether it's a square.
#[derive(Clone, Copy)]
struct Focus {
    at: DVec2,
    radius: f64,
    keep: f64,
    square: bool,
}

impl Focus {
    /// How far a square from `min` to `max` (world x, z) is from it.
    fn distance(&self, min: DVec2, max: DVec2) -> f64 {
        let d = (min - self.at).max(self.at - max).max(DVec2::ZERO);
        if self.square { d.x.max(d.y) } else { d.length() }
    }
}

/// What a terrain with colliders keeps.
pub(super) struct Colliders {
    surface: LargeTerrainColliders,
    solids: HashMap<(u32, u32), Solid>,
    foci: Vec<Focus>,
    gone: Vec<(u32, u32)>,
    heights: Vec<f32>,
}

impl LargeTerrain {
    /// Makes the ground solid round every entity with a
    /// [`ColliderFocus`] or [`SquareColliderFocus`] and a
    /// [`d3::Transform`](crate::d3::Transform): the camera's stand-in, the
    /// player, a tool's cursor, vehicles and other moving bodies. Each
    /// update, every finest-level tile within a focus's `radius` (on the
    /// ground, X and Z) gets a fixed heightfield collider (a
    /// [`TerrainCollider`] on an entity of its own at the tile's corner),
    /// which stays until the tile is beyond every focus's `keep_radius`.
    ///
    /// The finest tiles in reach are asked for as by
    /// [`request_region`](Self::request_region). Until one is in, its
    /// collider follows the finest tile loaded over it (the same ground
    /// [`cast_ray`](Self::cast_ray) and [`ground_at`](Self::ground_at)
    /// give), and it's made again from the tile itself when that arrives
    /// and whenever a [`refresh_region`](Self::refresh_region) swaps new
    /// heights in: the physics world sees the new ground in the same
    /// update the drawn ground changes. Collision meshes are made on the
    /// game's thread: about 0.01 ms for a 65 × 65 tile on a desktop CPU
    /// (the `terrain/collision-mesh-65` benchmark), and the physics world
    /// takes the new shape in its next step.
    ///
    /// The colliders follow the engine's [world origin](crate::origin) and
    /// [`set_offset`](Self::set_offset) as the tiles do.
    /// [`Physics3D::stream_colliders`](crate::d3::Physics::stream_colliders)
    /// may still switch them off away from its foci.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{LargeTerrain, LargeTerrainColliders, LargeTerrainDesc};
    /// # fn f(ctx: &mut Ctx) {
    /// let desc = LargeTerrainDesc::new(vec2(-8192.0, -8192.0), 16_384.0, 6);
    /// let terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), |_, out: &mut [f32]| out.fill(0.0))
    ///     .with_colliders(LargeTerrainColliders::default().with_friction(0.8));
    /// // Solid ground within 100 m of the player, kept out to 150 m.
    /// ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::ColliderFocus::new(100.0, 150.0)));
    /// # let _ = terrain;
    /// # }
    /// ```
    #[must_use]
    pub fn with_colliders(mut self, surface: LargeTerrainColliders) -> Self {
        self.colliders = Some(Box::new(Colliders {
            surface,
            solids: HashMap::new(),
            foci: Vec::new(),
            gone: Vec::new(),
            heights: Vec::new(),
        }));
        self
    }

    /// The collider entity of the finest-level tile under `(x, z)` (where
    /// it's drawn), if it has one now. After a load, ask again once the
    /// terrain was updated: the entity from before is gone.
    #[must_use]
    pub fn collider_at(&self, x: f32, z: f32) -> Option<Entity> {
        let colliders = self.colliders.as_deref()?;
        let key = self.finest_key_at(
            f64::from(x) + self.total_origin().x,
            f64::from(z) + self.total_origin().z,
        )?;
        colliders.solids.get(&(key.x, key.z)).and_then(|s| s.entity)
    }

    /// The finest-level tile under world `(x, z)`.
    fn finest_key_at(&self, wx: f64, wz: f64) -> Option<Key> {
        let level = self.desc.levels - 1;
        let side = 1u32 << level;
        let tile = f64::from(self.desc.size) / f64::from(side);
        let (u, v) = (
            (wx - f64::from(self.desc.corner.x)) / tile,
            (wz - f64::from(self.desc.corner.y)) / tile,
        );
        let inside = |t: f64| (0.0..=f64::from(side)).contains(&t);
        if !inside(u) || !inside(v) {
            return None;
        }
        let at = |t: f64| (t as u32).min(side - 1);
        Some(Key {
            level,
            x: at(u),
            z: at(v),
        })
    }

    /// Reads the foci and asks for the finest tiles in their reach (before
    /// the tiles are chosen).
    pub(super) fn want_collider_tiles(&mut self, ctx: &mut Ctx) {
        let Some(colliders) = self.colliders.as_deref_mut() else {
            return;
        };
        let origin = ctx.gfx.world_origin().position() + self.offset.as_dvec3();
        colliders.foci.clear();
        let foci = &mut colliders.foci;
        let mut add = |position: Vec3, radius: f32, keep: f32, square: bool| {
            if position.is_finite() && radius >= 0.0 {
                foci.push(Focus {
                    at: DVec2::new(f64::from(position.x) + origin.x, f64::from(position.z) + origin.z),
                    radius: f64::from(radius),
                    keep: f64::from(keep.max(radius)),
                    square,
                });
            }
        };
        ctx.world
            .query::<(&Transform3D, &ColliderFocus)>()
            .for_each(|(t, f)| add(t.position, f.radius, f.keep_radius, false));
        ctx.world
            .query::<(&Transform3D, &SquareColliderFocus)>()
            .for_each(|(t, f)| add(t.position, f.radius, f.keep_radius, true));
        for f in &colliders.foci {
            self.requests.push([
                f.at.x - f.radius,
                f.at.y - f.radius,
                f.at.x + f.radius,
                f.at.y + f.radius,
            ]);
        }
    }

    /// Makes, remakes and drops colliders for the foci read this update
    /// (after the tiles were uploaded and swapped).
    pub(super) fn update_colliders(&mut self, ctx: &mut Ctx) {
        let Some(mut colliders) = self.colliders.take() else {
            return;
        };
        let level = self.desc.levels - 1;
        let side = 1u32 << level;
        let tile = f64::from(self.desc.size) / f64::from(side);
        let corner = DVec2::new(f64::from(self.desc.corner.x), f64::from(self.desc.corner.y));
        let square = |x: u32, z: u32| {
            let min = corner + DVec2::new(f64::from(x), f64::from(z)) * tile;
            (min, min + DVec2::splat(tile))
        };
        // Drop those beyond every focus's keep radius.
        colliders.gone.clear();
        for &(x, z) in colliders.solids.keys() {
            let (min, max) = square(x, z);
            if !colliders.foci.iter().any(|f| f.distance(min, max) <= f.keep) {
                colliders.gone.push((x, z));
            }
        }
        for k in 0..colliders.gone.len() {
            if let Some(solid) = colliders.solids.remove(&colliders.gone[k]) {
                self.owned.changed(&mut ctx.world);
                if let Some(entity) = solid.entity {
                    ctx.world.despawn(entity);
                }
                ctx.physics3d.free(solid.mesh);
            }
        }
        // Those a load took the entity of get a new one, in a fixed order.
        colliders.gone.clear();
        for (&at, solid) in &colliders.solids {
            if solid.entity.is_none() {
                colliders.gone.push(at);
            }
        }
        colliders.gone.sort_unstable();
        for &(x, z) in &colliders.gone {
            if let Some(solid) = colliders.solids.get_mut(&(x, z)) {
                let at = self.drawn_corner(Key { level, x, z });
                solid.entity = Some(spawn_solid(ctx, &mut self.owned, at, solid.mesh, &colliders.surface));
            }
        }
        // Make those within a focus's radius, and remake those whose
        // ground changed.
        for f in 0..colliders.foci.len() {
            let focus = colliders.foci[f];
            let index = |v: f64, c: f64| ((v - c) / tile).floor().clamp(0.0, f64::from(side - 1)) as u32;
            let (x0, x1) = (
                index(focus.at.x - focus.radius, corner.x),
                index(focus.at.x + focus.radius, corner.x),
            );
            let (z0, z1) = (
                index(focus.at.y - focus.radius, corner.y),
                index(focus.at.y + focus.radius, corner.y),
            );
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let (min, max) = square(x, z);
                    if focus.distance(min, max) > focus.radius || colliders.solids.contains_key(&(x, z)) {
                        continue;
                    }
                    let key = Key { level, x, z };
                    if let Some((source, stamp)) = self.source_of(key)
                        && let Some(data) = self.collision_data(key, source, &mut colliders.heights)
                    {
                        let mesh = ctx.physics3d.add_mesh(&data);
                        let at = self.drawn_corner(key);
                        let entity = Some(spawn_solid(ctx, &mut self.owned, at, mesh, &colliders.surface));
                        colliders.solids.insert(
                            (x, z),
                            Solid {
                                entity,
                                mesh,
                                source,
                                stamp,
                            },
                        );
                    }
                }
            }
        }
        for (&(x, z), solid) in &mut colliders.solids {
            let key = Key { level, x, z };
            let Some((source, stamp)) = self.source_of(key) else {
                continue;
            };
            if (source, stamp) == (solid.source, solid.stamp) {
                continue;
            }
            let Some(data) = self.collision_data(key, source, &mut colliders.heights) else {
                continue;
            };
            let mesh = ctx.physics3d.add_mesh(&data);
            if let Some(entity) = solid.entity
                && let Some(c) = ctx.world.get_mut::<TerrainCollider>(entity)
            {
                c.mesh = mesh;
            }
            self.owned.changed(&mut ctx.world);
            ctx.physics3d.free(solid.mesh);
            *solid = Solid {
                entity: solid.entity,
                mesh,
                source,
                stamp,
            };
        }
        self.colliders = Some(colliders);
    }

    /// The finest loaded tile over finest-level tile `key` and its data stamp.
    fn source_of(&self, key: Key) -> Option<(Key, u64)> {
        let mut found = None;
        for level in 0..=key.level {
            let shift = key.level - level;
            let k = Key {
                level,
                x: key.x >> shift,
                z: key.z >> shift,
            };
            match self.nodes.get(&k).map(|n| &n.state) {
                Some(super::State::Loaded(tile)) => found = Some((k, tile.data.stamp)),
                _ => break,
            }
        }
        found
    }

    /// The collision heightfield for finest-level tile `key` from loaded
    /// tile `source`'s heights (its own, or a coarser tile's triangles
    /// sampled at its points); `None` for a tile that's all holes.
    fn collision_data(&self, key: Key, source: Key, heights: &mut Vec<f32>) -> Option<CollisionMeshData> {
        let grid = self.grid(source)?;
        let n = self.desc.resolution as usize;
        let size = self.desc.tile_size(key.level);
        heights.clear();
        if source == key {
            heights.extend_from_slice(grid.heights);
        } else {
            let [kx, kz] = super::corner_f64(&self.desc, key);
            let [sx, sz] = grid.corner;
            let cell = f64::from(size) / (n - 1) as f64;
            for j in 0..n {
                for i in 0..n {
                    let (x, z) = (kx - sx + i as f64 * cell, kz - sz + j as f64 * cell);
                    let h = grid.ground(x, z, grid.locate(x, z)).map_or(f32::NAN, |(y, _)| y as f32);
                    heights.push(h);
                }
            }
        }
        if heights.iter().all(|h| h.is_nan()) {
            return None;
        }
        Some(CollisionMeshData::heightfield(heights, size))
    }

    /// Moves the colliders' entities to where their tiles are drawn now.
    pub(super) fn place_colliders(&self, ctx: &mut Ctx) {
        let Some(colliders) = self.colliders.as_deref() else {
            return;
        };
        let level = self.desc.levels - 1;
        for (&(x, z), solid) in &colliders.solids {
            if let Some(entity) = solid.entity
                && let Some(t) = ctx.world.get_mut::<Transform3D>(entity)
            {
                t.position = self.drawn_corner(Key { level, x, z });
            }
        }
    }

    /// Forgets the colliders' entities, without touching them.
    pub(super) fn forget_colliders(&mut self) {
        for solid in self.colliders.iter_mut().flat_map(|c| c.solids.values_mut()) {
            solid.entity = None;
        }
    }

    /// Despawns every collider and frees its mesh.
    pub(super) fn clear_colliders(&mut self, ctx: &mut Ctx) {
        if let Some(colliders) = self.colliders.as_deref_mut() {
            for (_, solid) in colliders.solids.drain() {
                if let Some(entity) = solid.entity {
                    ctx.world.despawn(entity);
                }
                ctx.physics3d.free(solid.mesh);
            }
        }
    }

    /// How many colliders it has now.
    pub(super) fn collider_count(&self) -> usize {
        self.colliders.as_deref().map_or(0, |c| c.solids.len())
    }
}
