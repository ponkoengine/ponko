//! A level file spawned into the running world, beside what is there:
//! [`Ctx::spawn_scene`](crate::ctx::Ctx::spawn_scene).

use std::collections::{HashMap, HashSet};

use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Placement, PrefabParts, place_root, placed_by_parent};
use crate::ctx::Ctx;
use crate::d2::Transform as T2;
#[cfg(feature = "3d")]
use crate::d3::Transform as T3;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::{EntityName, PrefabInstance};
use crate::level_memory::BelongsToLevel;
use crate::reflect::{self, WorldReflect};
use crate::stand_in::Missing;

/// On the entity [`Ctx::spawn_scene`] returns: which level file it is the
/// root of, and the entities it spawned.
#[derive(Clone, Debug, Default, PartialEq, Component, Serialize, Deserialize)]
pub struct SceneRoot {
    /// The level's file.
    pub path: String,
    /// The entities by their ids in the file, in its order.
    entities: Vec<(u64, Entity)>,
}

impl SceneRoot {
    /// The entity that has the id `id` in the file. It may be despawned by
    /// now.
    #[must_use]
    pub fn entity(&self, id: u64) -> Option<Entity> {
        self.entities.iter().find(|(i, _)| *i == id).map(|(_, e)| *e)
    }

    /// Every entity that came with the level, in the file's order. Some may
    /// be despawned by now.
    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.entities.iter().map(|(_, e)| *e)
    }

    /// The root of the level file `path`, whose entities are `entities`.
    pub(crate) fn of(path: &str, entities: Vec<(u64, Entity)>) -> Self {
        let path = path.to_string();
        Self { path, entities }
    }

    /// The entities are these now, by their ids in the file.
    pub(crate) fn set_entities(&mut self, entities: Vec<(u64, Entity)>) {
        self.entities = entities;
    }

    /// `e` isn't the level's any more.
    pub(crate) fn let_go(&mut self, e: Entity) {
        self.entities.retain(|(_, o)| *o != e);
    }
}

/// # Scenes and prefabs
impl Ctx {
    /// Spawns the level file `assets/<path>` (what
    /// [`save_scene`](Self::save_scene) and the editor write) into the
    /// running world, beside what is there, and returns its root. The world
    /// keeps everything it has: a dungeon next to the town, the next part of
    /// a long level, a boss room that is thrown away afterwards.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
    /// let cave = ctx.spawn_scene("levels/cave.json", vec2(2000.0, 0.0))?;
    /// // Later, all of it goes again:
    /// ctx.despawn_level(cave);
    /// # Ok(()) }
    /// ```
    ///
    /// Every entity is a new one, so the same file can be there twice.
    /// Components that name another entity of the file name its new one;
    /// [`SceneRoot::entity`] finds one by its id in the file. All of them
    /// have [`BelongsToLevel`] with the root: they go with
    /// [`despawn_level`](Self::despawn_level), and one whose
    /// `BelongsToLevel` is taken off stays.
    ///
    /// `at` moves the level as [`spawn_prefab`](Self::spawn_prefab) moves a
    /// prefab: a `Vec2` or a `d2::Transform` what is 2D in it, a `Vec3` or a
    /// `d3::Transform` what is 3D. Moving the root afterwards moves nothing.
    ///
    /// Only the entities come. The level's resources and its
    /// [look](crate::look::LevelLook) (light, sky, camera) are for a level
    /// that is the whole world, which [`load_scene`](Self::load_scene)
    /// makes; the running world keeps its own.
    ///
    /// To have no pause here, load it ahead with
    /// [`AssetGroup::scene`](crate::assets::AssetGroup::scene). To have the
    /// level remember what happened in it, use
    /// [`enter_level`](Self::enter_level), which takes these files too.
    ///
    /// # Errors
    ///
    /// Those of [`load_scene`](Self::load_scene) for the file. Nothing is
    /// spawned then.
    pub fn spawn_scene(&mut self, path: &str, at: impl Into<Placement>) -> Result<Entity, Error> {
        let _loading = crate::slow_frames::loading("spawn_scene", path);
        let scene = self.read_scene_json(path)?;
        self.spawn_scene_json(path, &scene, at.into())
    }

    /// [`spawn_scene`](Self::spawn_scene) of the file `path`, which holds
    /// `scene`.
    pub(crate) fn spawn_scene_json(&mut self, path: &str, scene: &Value, at: Placement) -> Result<Entity, Error> {
        let in_scene = |e: Error| e.context(path).with_path(path);
        let level = self.expand_level(scene).map_err(in_scene)?;
        let save = reflect::migrate_save(&self.world, &level.world).map_err(|e| in_scene(e.into()))?;
        self.load_assets_named(&save, Missing::StandsIn).map_err(in_scene)?;
        // Checked in a world of its own, so that a broken file spawns nothing.
        reflect::scratch(&self.world)
            .load(&save)
            .map_err(|e| in_scene(reflect::locate_load_error(&self.world, &save, e)))?;
        let root = self.world.spawn((SceneRoot::default(),));
        place_root(&mut self.world, root, Some(at));
        let empty = Vec::new();
        let items = save["entities"].as_array().unwrap_or(&empty);
        let entities: Vec<(u64, Entity)> = items
            .iter()
            .filter_map(|item| Some((item["entity"].as_u64()?, self.world.spawn((BelongsToLevel(root),)))))
            .collect();
        let new: HashMap<Entity, Entity> = entities.iter().map(|&(id, e)| (Entity::from_bits(id), e)).collect();
        let spawned: Vec<Entity> = entities.iter().map(|&(_, e)| e).collect();
        let path = path.to_string();
        self.world.insert(
            root,
            SceneRoot {
                path: path.clone(),
                entities,
            },
        );
        if let Err(e) = self.fill_scene(root, items, &new, &spawned) {
            self.despawn_with_all(root);
            return Err(e.context(path.as_str()).with_path(&path));
        }
        #[cfg(feature = "3d")]
        self.load_characters();
        crate::tilemap::follow_maps(self);
        #[cfg(feature = "3d")]
        crate::blocks::follow(self);
        crate::hierarchy::settle(&mut self.world);
        self.report_missing(&path, level.missing);
        let ids = self
            .world
            .get::<SceneRoot>(root)
            .map(|r| r.entities.clone())
            .unwrap_or_default();
        self.follow_spawned_level(&path, scene, level.names, &ids, root);
        Ok(root)
    }

    /// Gives the entities `spawned` for `items` of a level their components,
    /// and moves them to where the level's `root` is.
    fn fill_scene(
        &mut self,
        root: Entity,
        items: &[Value],
        new: &HashMap<Entity, Entity>,
        spawned: &[Entity],
    ) -> Result<(), Error> {
        for (item, &e) in items.iter().zip(spawned) {
            for (name, value) in item["components"].as_object().into_iter().flatten() {
                // The level this file was itself part of isn't here.
                if name == "BelongsToLevel" {
                    continue;
                }
                // An id the file doesn't have would be anybody here.
                Entity::with_remap_only(new, || reflect::put_json(&mut self.world, e, name, value.clone()))
                    .map_err(|e| Error::new(ErrorKind::Json, e.to_string()))?;
            }
        }
        let free: Vec<Entity> = spawned
            .iter()
            .copied()
            .filter(|&e| placed_by_parent(&self.world, e).is_none())
            .collect();
        let at = self.world.get::<T2>(root).copied();
        #[cfg(feature = "3d")]
        let at3d = self.world.get::<T3>(root).copied();
        for e in free {
            if let Some(at) = at
                && let Some(t) = self.world.get_mut::<T2>(e)
            {
                *t = at.to_world(t);
            }
            #[cfg(feature = "3d")]
            if let Some(at) = at3d
                && let Some(t) = self.world.get_mut::<T3>(e)
            {
                *t = crate::attach::compose3d(&at, t);
            }
        }
        #[cfg(feature = "3d")]
        crate::three::give_terrain_tiles(self, spawned)?;
        Ok(())
    }

    /// The objects of the level file spawned at `root`: their ids in the
    /// file, the names a class can have, and the entity. The parts of a
    /// prefab are its root's.
    pub(crate) fn scene_objects(&self, root: Entity) -> Vec<(String, Vec<String>, Entity)> {
        let Some(scene) = self.world.get::<SceneRoot>(root) else {
            return Vec::new();
        };
        let parts: HashSet<Entity> = scene
            .entities()
            .filter_map(|e| self.world.get::<PrefabParts>(e))
            .flat_map(|p| p.0.iter().copied())
            .collect();
        let object = |&(id, e): &(u64, Entity)| {
            let mut classes = Vec::new();
            classes.extend(self.world.get::<EntityName>(e).map(|n| n.0.clone()));
            classes.extend(self.world.get::<PrefabInstance>(e).map(|p| p.path.clone()));
            (id.to_string(), classes, e)
        };
        scene
            .entities
            .iter()
            .filter(|(_, e)| self.world.is_alive(*e) && !parts.contains(e))
            .map(object)
            .collect()
    }
}
