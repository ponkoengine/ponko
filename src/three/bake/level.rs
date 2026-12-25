//! Baking a level file.

use std::collections::HashMap;

use glam::Vec3;
use ponko_ecs::{Entity, World};

use super::{BakedLevel, BakedLighting, LightBakeScene, LightBakeSettings, Lightmapped, Unbaked, bake_lighting};
use crate::ctx::Ctx;
use crate::error::Error;
use crate::three::{Assets3D, LodGroup, Model, Transform3D};

/// How many probes a level gets at most: 256 rays each take a second or two.
const PROBES: f32 = 60_000.0;

/// # Baking a level's light
impl Ctx {
    /// Loads the level `assets/<path>` in the place of this world and bakes
    /// its light: what `ponko bake` and the editor's "Bake the light" do.
    /// Save it with
    /// [`to_bytes`](crate::render::BakedLighting::to_bytes) and name the
    /// file in the level's look
    /// ([`LevelLook::baked`](crate::look::LevelLook::baked)); then the level
    /// is shown with it whenever it is loaded.
    ///
    /// Bodies that move, what is held and what hangs off those, models with
    /// bones, and everything [`Unbaked`] are left out. Probes stand a metre
    /// apart, or further in a level that would need more than 60 000 of them.
    /// Models with lightmap coordinates get lightmaps too.
    ///
    /// Call it in a run of its own (a tool, a test), before anything the
    /// level uses is loaded: what was loaded before
    /// [`keep_bake_sources`](crate::gfx::Graphics::keep_bake_sources) can't be
    /// read any more, and is told.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Bake", 1, 1).run_headless_with(0, |ctx| {
    ///     let light = ctx.bake_level("levels/house.json").expect("the level loads");
    ///     std::fs::write("assets/levels/house.lit", light.to_bytes()).expect("written");
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`load_scene`](Self::load_scene).
    pub fn bake_level(&mut self, path: &str) -> Result<BakedLighting, Error> {
        self.gfx.keep_bake_sources(true);
        self.look.bake.baking = true;
        let baked = self.load_scene(path).and_then(|()| self.bake_loaded(path));
        self.look.bake.baking = false;
        baked
    }

    fn bake_loaded(&mut self, path: &str) -> Result<BakedLighting, Error> {
        let (_, text) = self.assets.read_text(path)?;
        let level = serde_json::from_str(&text).unwrap_or_default();
        for entity in moving(&mut self.world) {
            self.world.insert(entity, Unbaked);
        }
        let mut scene = LightBakeScene::new(&self.scene3d.lighting, &self.scene3d.sky);
        let added = scene.add_world(&mut self.world, &self.gfx)?;
        if !added.skipped().is_empty() {
            ponko_base::say!(
                Warn,
                "{path}: {} models aren't in the baked light: they were loaded before it was asked for",
                added.skipped().len()
            );
        }
        let (low, high) = scene.around();
        let size = (high - low).max(Vec3::ONE);
        let settings = LightBakeSettings {
            samples: 256,
            probe_spacing: (size.x * size.y * size.z / PROBES).cbrt().max(1.0),
            ..LightBakeSettings::default()
        };
        let mut baked = bake_lighting(&scene, &settings)?;
        let keys: HashMap<Entity, u64> = level_models(&mut self.world, &self.gfx.assets3d).collect();
        let models = added.entries().iter().filter_map(|&(entity, index)| {
            baked.lightmap(index)?;
            Some((*keys.get(&entity)?, index as u32))
        });
        baked.level = Some(BakedLevel {
            models: models.collect(),
            mark: self.level_mark(&level),
        });
        Ok(baked)
    }
}

/// What moves in a level, or can be carried away, with all that hangs off it.
fn moving(world: &mut World) -> Vec<Entity> {
    let mut out: Vec<Entity> = world
        .query::<(Entity, &crate::three::HeldItem)>()
        .iter()
        .map(|(entity, _)| entity)
        .collect();
    #[cfg(feature = "physics3d")]
    {
        use crate::collision::BodyKind;
        use crate::d3::RigidBody;
        let mut bodies = world.query::<(Entity, &RigidBody)>();
        out.extend(bodies.iter().filter(|(_, b)| b.kind != BodyKind::Fixed).map(|(e, _)| e));
    }
    let mut hanging: HashMap<Entity, Vec<Entity>> = HashMap::new();
    for (entity, on) in world.query::<(Entity, &crate::attach::Attached3D)>().iter() {
        hanging.entry(on.to).or_default().push(entity);
    }
    let mut next = 0;
    while let Some(&entity) = out.get(next) {
        // Taken out, so that a ring of them ends.
        out.extend(hanging.remove(&entity).unwrap_or_default());
        next += 1;
    }
    out
}

/// Every model of `world`, with what it is known by in a bake: its place
/// and its size.
fn level_models<'a>(world: &'a mut World, assets: &'a Assets3D) -> impl Iterator<Item = (Entity, u64)> + 'a {
    let models: Vec<_> = world
        .query::<(Entity, &Transform3D, Option<&Model>, Option<&LodGroup>)>()
        .iter()
        .filter_map(|(entity, at, model, group)| {
            let first = || Some(group?.levels.first()?.renderers.first()?.mesh);
            let mesh = model.map(|m| m.mesh).or_else(first)?;
            Some((entity, at.matrix(), mesh))
        })
        .collect();
    models.into_iter().map(|(entity, matrix, mesh)| {
        let (center, radius) = assets.bounds.get(mesh.slot() as usize).copied().unwrap_or_default();
        let mut key = 0;
        let numbers = matrix.to_cols_array();
        for n in numbers.into_iter().chain(center.to_array()).chain([radius]) {
            let hundredths = (n * 100.0).round() as i32;
            crate::look::baked::bytes(&mut key, &hundredths.to_le_bytes());
        }
        (entity, key)
    })
}

/// Gives the models of a loaded level the lightmaps they were baked with.
pub(crate) fn put_level_lightmaps(world: &mut World, assets: &Assets3D, level: &BakedLevel) {
    let mut places: HashMap<u64, Vec<u32>> = HashMap::new();
    for &(key, index) in level.models.iter().rev() {
        places.entry(key).or_default().push(index);
    }
    let found: Vec<(Entity, u32)> = level_models(world, assets)
        .filter_map(|(entity, key)| Some((entity, places.get_mut(&key)?.pop()?)))
        .collect();
    for (entity, index) in found {
        world.insert(entity, Lightmapped(index));
    }
}
