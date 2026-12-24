//! What the ground of a terrain file asks of the [`LargeTerrain`] that draws
//! it: to lie where its entity is, to be whole in the first frame it shows,
//! and to have a change in it in the same frame.

use std::sync::{Arc, PoisonError, RwLock};

use glam::{Vec2, Vec3};

use super::{Eye, LargeTerrain, LargeTerrainDesc, Node, State, TerrainRegion, free_gpu, region_of};
use crate::camera::RenderLayers;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::three::{Camera3D, Material, Mesh, Model, ShadowMesh, TerrainMap};

/// Squares along a side of a tile.
const TILE: usize = 64;

/// How far, in pixels, file ground may stray from its heights.
const ERROR: f32 = 1.5;

impl LargeTerrain {
    /// The drawn ground of `map`, for an entity at `place`.
    pub(crate) fn of_map(map: &Arc<RwLock<TerrainMap>>, material: Material, place: Transform3D) -> Self {
        let (cells, spacing, size) = {
            let map = map.read().unwrap_or_else(PoisonError::into_inner);
            (map.points() - 1, f64::from(map.spacing()), map.size())
        };
        let tile = cells.min(TILE).next_power_of_two().max(2);
        let mut levels = 1;
        while tile << (levels - 1) < cells {
            levels += 1;
        }
        let whole = (spacing * (tile << (levels - 1)) as f64) as f32;
        let desc = LargeTerrainDesc::new(Vec2::ZERO, whole, levels)
            .with_resolution(tile as u32 + 1)
            .with_max_screen_error(ERROR)
            .with_max_uploads(16);
        let of = Arc::clone(map);
        // The levels were counted from a grid a `Vec` holds, so they are few.
        let mut terrain = Self::new(desc, material, move |region: &TerrainRegion, out: &mut [f32]| {
            fill(
                &of.read().unwrap_or_else(PoisonError::into_inner),
                region,
                spacing,
                levels,
                out,
            );
        });
        terrain.place = Some(place);
        terrain.limit = size;
        terrain
    }

    /// Its tiles for `cameras`, at once: whole when it shows for the first
    /// time, and later while finer ones are on their way.
    pub(crate) fn draw_for<'a>(&mut self, ctx: &mut Ctx, cameras: impl Iterator<Item = &'a Camera3D>) {
        let place = self.place.unwrap_or_default();
        let window = ctx.window_size().y;
        let scale = place.scale.abs().max_element().max(1e-6);
        let eyes: Vec<Eye> = cameras
            .map(|camera| {
                let height = camera.viewport().y;
                let away = place.rotation.inverse() * (camera.position - place.position);
                Eye::new(away / scale, camera.fov_y, if height > 0.0 { height } else { window })
            })
            .filter(|eye| eye.at.is_finite())
            .collect();
        if eyes.is_empty() {
            return;
        }
        if self.nodes.is_empty() {
            let (loading, uploads) = (self.desc.max_loading, self.desc.max_uploads);
            (self.desc.max_loading, self.desc.max_uploads) = (u32::MAX, u32::MAX);
            // Each pass brings a level.
            for _ in 0..=self.desc.levels + 1 {
                self.see(ctx, &eyes);
                self.finish_builds();
            }
            (self.desc.max_loading, self.desc.max_uploads) = (loading, uploads);
        }
        self.see(ctx, &eyes);
    }

    fn see(&mut self, ctx: &mut Ctx, eyes: &[Eye]) {
        let start = crate::perf::Instant::now();
        self.frame += 1;
        self.forget_replaced(ctx);
        self.respawn_tiles(ctx);
        self.update_eyes(ctx, eyes, start);
    }

    /// Waits for the tiles that are building.
    fn finish_builds(&mut self) {
        let building = |state: &State| matches!(state, State::Loading(_));
        let keys: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, n)| building(&n.state))
            .map(|(k, _)| *k)
            .collect();
        for key in keys {
            if let Some(Node {
                state: State::Loading(job),
                used,
            }) = self.nodes.remove(&key)
            {
                let state = State::Ready(Box::new(job.wait()));
                self.nodes.insert(key, Node { state, used });
            }
        }
    }

    /// Builds the tiles over `min` to `max` (x, z from its corner) again
    /// from the heights as they are now, before the next frame is drawn.
    pub(crate) fn refresh_now(&mut self, ctx: &mut Ctx, min: Vec2, max: Vec2) {
        let (lo, hi) = (min.as_dvec2().to_array(), max.as_dvec2().to_array());
        let desc = self.desc;
        self.forget_replaced(ctx);
        let mut old = Vec::new();
        let mut shown = Vec::new();
        for (&key, node) in &self.nodes {
            if region_of(&desc, key).reads_inside(lo, hi) {
                match node.state {
                    State::Loaded(_) => shown.push(key),
                    // Read before the change: asked for again.
                    _ => old.push(key),
                }
            }
        }
        for key in old {
            self.nodes.remove(&key);
        }
        let jobs: Vec<_> = shown.into_iter().map(|key| (key, self.spawn_build(key))).collect();
        for (key, job) in jobs {
            let built = job.wait();
            self.builds += 1;
            // The same mesh with other corners, where it still has some.
            let mesh = match self.nodes.get(&key).map(|n| &n.state) {
                Some(State::Loaded(tile)) => tile.data.gpu.as_ref().filter(|g| g.paint.is_none()).map(|g| g.mesh),
                _ => None,
            };
            if let Some(mesh) = mesh.filter(|_| !built.mesh.indices.is_empty())
                && ctx.gfx.try_update_mesh(mesh, &built.mesh).is_ok()
            {
                self.stamps += 1;
                let stamp = self.stamps;
                if let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) {
                    let data = &mut tile.data;
                    (data.error, data.min_y, data.max_y) = (built.error, built.min_y, built.max_y);
                    data.stamp = stamp;
                    data.ground = super::Heightfield::from_vec(built.heights, desc.tile_size(key.level));
                }
                self.touched.push(key);
                continue;
            }
            let data = self.upload_tile(ctx, key, built);
            let at = self.tile_transform(key);
            let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) else {
                free_gpu(ctx, data.gpu);
                continue;
            };
            let old = std::mem::replace(&mut tile.data, data);
            if let Some(entity) = tile.entity.take() {
                ctx.world.despawn(entity);
            }
            if let Some(gpu) = &tile.data.gpu {
                let mesh = if tile.shown { gpu.mesh } else { Mesh::NONE };
                let (layers, shadows) = (self.layers, desc.shadows);
                let entity =
                    crate::three::ground_entity::spawn(&mut ctx.world, &mut self.owned, at, mesh, layers, shadows);
                tile.entity = Some(entity);
            }
            self.owned.changed(&mut ctx.world);
            free_gpu(ctx, old.gpu);
            self.touched.push(key);
        }
        self.update_bounds();
    }

    /// Moves it to where its entity is now.
    pub(crate) fn place_at(&mut self, ctx: &mut Ctx, place: Transform3D) {
        self.place = Some(place);
        self.set_offset(ctx, Vec3::ZERO);
    }

    /// On which layers it is drawn, and whether it casts shadows.
    pub(crate) fn set_look(&mut self, ctx: &mut Ctx, layers: RenderLayers, shadows: bool) {
        if self.layers != layers {
            self.set_layers(ctx, layers);
        }
        if self.desc.shadows == shadows {
            return;
        }
        self.desc.shadows = shadows;
        self.forget_replaced(ctx);
        for node in self.nodes.values() {
            if let State::Loaded(tile) = &node.state
                && let Some(entity) = tile.entity
                && ctx.world.has::<Model>(entity)
            {
                if shadows {
                    ctx.world.remove::<ShadowMesh>(entity);
                } else {
                    ctx.world.insert(entity, ShadowMesh(None));
                }
            }
        }
        self.owned.changed(&mut ctx.world);
    }
}

/// The heights of `map` at the points of `region`, `spacing` apart in the
/// map, for a terrain of `levels` levels.
fn fill(map: &TerrainMap, region: &TerrainRegion, spacing: f64, levels: u32, out: &mut [f32]) {
    let (corner, apart) = region.exact();
    let first = corner.map(|c| (c / spacing).round() as i64);
    let step = (apart / spacing).round().max(1.0) as i64;
    let last = map.points() as i64 - 1;
    // Where the ground ends between a tile's corners, those beyond lie on
    // its edge.
    let between = if region.level() + 1 < levels { 2 * step } else { step };
    let ends = last % between != 0;
    let on = |k: i64| if ends { k.min(last) } else { k };
    let inside = 0..=last;
    for (j, row) in out.chunks_mut(region.count()).enumerate() {
        let z = on(first[1] + j as i64 * step);
        for (i, h) in row.iter_mut().enumerate() {
            let x = on(first[0] + i as i64 * step);
            *h = if !inside.contains(&x) || !inside.contains(&z) {
                map.reach(x, z)
            } else if map.is_hole(x as usize, z as usize) {
                f32::NAN
            } else {
                map.height(x as usize, z as usize)
            };
        }
    }
}
