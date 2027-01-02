//! Level files that are saved while the game runs. What changed in the file
//! since it was last read is brought into the world, and nothing else: what
//! the game itself changed, or took away, stays as the game has it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ponko_ecs::{Entity, EntityNames, World};
use serde_json::{Map, Value};

#[cfg(feature = "3d")]
use super::level::rounded3d;
use super::level::{Instance, Place, Poses, came_back, content, entity_with_id, names_of, rounded2d, same_component};
use super::{PrefabParts, Spawning, placed_by_parent};
use crate::ctx::Ctx;
use crate::d2::Transform as T2;
#[cfg(feature = "3d")]
use crate::d3::Transform as T3;
use crate::error::Error;
use crate::hierarchy::{EntityName, PrefabInstance};
use crate::hot_reload::Asset;
use crate::level_began::LevelWhy;
use crate::level_memory::BelongsToLevel;
use crate::look::LevelLook;
use crate::look::show::Show;
use crate::reflect::{self, WorldReflect};
use crate::stand_in::Missing;

type Components = Map<String, Value>;

/// Where a level was put in the world.
#[derive(Clone, Copy, Default)]
struct Spot {
    d2: Option<T2>,
    #[cfg(feature = "3d")]
    d3: Option<T3>,
}

impl Spot {
    /// The transform `value` (component `name`), which is as the file has
    /// it, in the world; `back`: the other way round.
    fn carry(self, name: &str, value: Value, back: bool) -> Value {
        let carried = match name {
            "Transform2D" => self.d2.filter(|at| *at != T2::default()).and_then(|at| {
                let t: T2 = ponko_base::floats::read(&value).ok()?;
                let t = if back {
                    rounded2d(at.to_local(&t))
                } else {
                    at.to_world(&t)
                };
                reflect::with_short_floats(|| reflect::to_json(&t)).ok()
            }),
            #[cfg(feature = "3d")]
            "Transform3D" => self.d3.filter(|at| *at != T3::default()).and_then(|at| {
                let t: T3 = ponko_base::floats::read(&value).ok()?;
                let t = match back {
                    true => rounded3d(crate::attach::relative3d(&at, &t)),
                    false => crate::attach::compose3d(&at, &t),
                };
                reflect::with_short_floats(|| reflect::to_json(&t)).ok()
            }),
            _ => None,
        };
        carried.unwrap_or(value)
    }
}

/// A level file the world has the entities of.
pub(crate) struct OpenLevel {
    path: String,
    /// The file as it is in the world.
    file: Value,
    /// The level's root; none for one that [`Ctx::load_scene`] loaded.
    root: Option<Entity>,
    /// Whether the world became this level: with its resources, and the ids
    /// of the file.
    whole: bool,
    at: Spot,
    /// The entities by what the file calls them: `12`, and `12/wheel` for a
    /// part of the prefab it links to.
    entities: HashMap<String, Entity>,
}

impl OpenLevel {
    pub(super) fn root(&self) -> Option<Entity> {
        self.root
    }

    pub(super) fn is_whole(&self) -> bool {
        self.whole
    }
}

/// A level file put together in a world of its own.
struct Apart {
    world: World,
    /// In the file's order.
    members: Vec<(String, Entity)>,
    names: Rc<EntityNames>,
    missing: Vec<String>,
}

impl Apart {
    fn find(&self, name: &str) -> Option<Entity> {
        self.names.get(name)
    }

    fn content(&self, e: Entity) -> Result<Components, Error> {
        content(&self.world, e, &self.names, &Poses::default(), Place::World)
    }

    /// The prefab instance that `e` is the root of, and its parts' names.
    fn record(&self, e: Entity) -> (Option<&PrefabInstance>, Option<Vec<&str>>) {
        let parts = self.world.get::<PrefabParts>(e);
        let parts = parts.map(|parts| parts.0.iter().filter_map(|&p| self.names.name(p)).collect());
        (self.world.get::<PrefabInstance>(e), parts)
    }
}

/// What the file changed of an entity: a component before and after, as the
/// file has it.
pub(crate) struct FileChange {
    pub(crate) component: String,
    was: Option<Value>,
    now: Option<Value>,
    at: Spot,
    /// Whether its place is that in the world, not one its parent gives it.
    free: bool,
}

impl FileChange {
    /// `have`, a value of the component in the world, with what the file
    /// changed: `None` for no such component, and whether something the file
    /// changed is not as the file had it, and stays.
    pub(crate) fn on(&self, have: Option<&Value>) -> (Option<Value>, bool) {
        let name = &*self.component;
        let carry = |value: Value, back| {
            if self.free {
                self.at.carry(name, value, back)
            } else {
                value
            }
        };
        let have = have.map(|value| carry(value.clone(), true));
        let (out, kept) = match (&self.was, &self.now, have) {
            (_, None, _) => (None, false),
            // The game put it there, or took it away.
            (None, Some(now), Some(have)) => (Some(have.clone()), !same_component(name, now, &have)),
            (Some(_), Some(_), None) => (None, true),
            (None, Some(now), None) => (Some(now.clone()), false),
            (Some(was), Some(now), Some(have)) => {
                let mut kept = false;
                let out = both(name, was, now, &have, &mut kept);
                (Some(out), kept)
            }
        };
        (out.map(|value| carry(value, false)), kept)
    }
}

/// `have` with what changed from `was` to `now`, where it still is as `was`;
/// `kept` is set where it isn't.
fn both(name: &str, was: &Value, now: &Value, have: &Value, kept: &mut bool) -> Value {
    if same_component(name, was, now) || same_component(name, have, now) {
        return have.clone();
    }
    if same_component(name, have, was) {
        return now.clone();
    }
    let (Value::Object(old), Value::Object(new), Value::Object(map)) = (was, now, have) else {
        *kept = true;
        return have.clone();
    };
    let mut out = map.clone();
    for key in old.keys().filter(|key| !new.contains_key(*key)) {
        out.remove(key);
    }
    for (key, now) in new {
        match (old.get(key), map.get(key)) {
            (Some(was), Some(have)) => drop(out.insert(key.clone(), both(name, was, now, have, kept))),
            (None, None) => drop(out.insert(key.clone(), now.clone())),
            (None, Some(have)) => *kept |= !same_component(name, have, now),
            (Some(was), None) => *kept |= !same_component(name, was, now),
        }
    }
    Value::Object(out)
}

impl Ctx {
    /// The level file `level` from `path`, put together beside the world.
    fn level_apart(&mut self, path: &str, level: &Value) -> Result<Apart, Error> {
        let in_scene = |e: Error| e.context(path).with_path(path);
        let level = self.expand_level(level).map_err(in_scene)?;
        let save = reflect::migrate_save(&self.world, &level.world).map_err(|e| in_scene(e.into()))?;
        self.load_assets_named(&save, Missing::StandsIn).map_err(in_scene)?;
        let mut world = reflect::scratch(&self.world);
        world
            .load(&save)
            .map_err(|e| in_scene(reflect::locate_load_error(&self.world, &save, e)))?;
        crate::hierarchy::settle(&mut world);
        let members: Vec<(String, Entity)> = level
            .names
            .into_iter()
            .map(|(id, name)| (name, Entity::from_bits(id)))
            .collect();
        Ok(Apart {
            names: Rc::new(names_of(members.iter().map(|(name, e)| (name, e)))),
            world,
            members,
            missing: level.missing,
        })
    }

    /// The level `assets/<path>` as its file has it, in a world beside the
    /// game's, and the file's text.
    pub(crate) fn level_beside(&mut self, path: &str) -> Result<(World, String), Error> {
        let (_, text) = self.assets.read_text(path)?;
        let scene: Value = serde_json::from_str(&text)
            .map_err(|e| crate::error::json_syntax(&text, &e).context(path).with_path(path))?;
        let level = self.level_apart(path, &scene)?;
        Ok((level.world, text))
    }

    /// Follows the level file `path`, which `file` is of: the world became
    /// it. `names` are the ids of its entities, with what the file calls
    /// them.
    pub(super) fn follow_loaded_level(&mut self, path: &str, file: Value, names: Vec<(u64, String)>) {
        let entities = names.into_iter().map(|(id, name)| (name, Entity::from_bits(id)));
        let level = OpenLevel {
            path: path.to_string(),
            file,
            root: None,
            whole: true,
            at: Spot::default(),
            entities: entities.collect(),
        };
        self.follow_level(level);
    }

    /// As [`follow_loaded_level`](Self::follow_loaded_level), for one that
    /// was spawned beside what was there: `ids` are the entities by the ids
    /// in `names`.
    pub(super) fn follow_spawned_level(
        &mut self,
        path: &str,
        file: &Value,
        names: Vec<(u64, String)>,
        ids: &[(u64, Entity)],
        root: Entity,
    ) {
        if !self.assets.watcher.on() {
            return;
        }
        let ids: HashMap<u64, Entity> = ids.iter().copied().collect();
        let entities = names.into_iter().filter_map(|(id, name)| Some((name, *ids.get(&id)?)));
        let level = OpenLevel {
            path: path.to_string(),
            file: file.clone(),
            root: Some(root),
            whole: false,
            at: Spot {
                d2: self.world.get::<T2>(root).copied(),
                #[cfg(feature = "3d")]
                d3: self.world.get::<T3>(root).copied(),
            },
            entities: entities.collect(),
        };
        self.follow_level(level);
    }

    fn follow_level(&mut self, level: OpenLevel) {
        if !self.assets.watcher.on() {
            return;
        }
        let world = &self.world;
        self.open_levels
            .retain(|open| open.root.is_none_or(|root| world.is_alive(root)));
        if let Some(file) = self.saved_place(&level.path) {
            self.assets.watcher.watch(&level.path, file, Asset::SceneFile);
        }
        self.open_levels.push(level);
    }

    /// The level that is the whole world has the root `root` from now on.
    pub(crate) fn loaded_level_root(&mut self, root: Entity) {
        if let Some(open) = self.open_levels.iter_mut().find(|open| open.whole) {
            open.root = Some(root);
        }
    }

    /// Where the level `path` is saved: not in the editor's copies of what
    /// wasn't saved when it started the game.
    fn saved_place(&self, path: &str) -> Option<PathBuf> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(edits) = crate::played::asked(crate::played::EDITS).map(PathBuf::from) {
            let mut roots = crate::assets::asset_roots();
            roots.retain(|root| *root != edits);
            return crate::assets::write_path(&roots, path).ok();
        }
        self.gfx.place_of(path)
    }

    /// The game itself wrote the level that is its world to `path`: `file`
    /// is what the world has now.
    pub(super) fn followed_level_saved(&mut self, path: &str, file: &Value) {
        let Some(at) = self.open_levels.iter().position(|open| open.whole && open.path == path) else {
            return;
        };
        let mut entities = HashMap::new();
        for id in file["entities"].as_array().into_iter().flatten() {
            let Some(id) = id["entity"].as_u64() else { continue };
            let e = entity_with_id(&self.world, Entity::from_bits(id));
            match Instance::of(&self.world, e) {
                Some(instance) => entities.extend(instance.members(&id.to_string())),
                None => drop(entities.insert(id.to_string(), e)),
            }
        }
        let open = &mut self.open_levels[at];
        open.file = file.clone();
        open.entities = entities;
    }

    /// Reads the level `path` again from `file`, which was saved, and brings
    /// what changed in it to where the level is in the world. On an error
    /// everything stays as it was.
    pub(crate) fn reload_scene(&mut self, path: &str, file: &Path) -> Result<(), String> {
        let world = &self.world;
        self.open_levels
            .retain(|open| open.root.is_none_or(|root| world.is_alive(root)));
        if !self.open_levels.iter().any(|open| open.path == path) {
            return Ok(());
        }
        if self.session_active() {
            return Err("a lockstep session is running, and this would change only this peer".into());
        }
        let text = crate::assets::read_to_string(file)?;
        let now: Value = serde_json::from_str(&text).map_err(|e| String::from(crate::error::json_syntax(&text, &e)))?;
        if !reflect::is_world_save(&now) {
            return Err("it isn't a level any more: \"format\" isn't \"ponko-world\"".into());
        }
        // It counts from here on, not what the editor had when it began.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(edits) = crate::played::asked(crate::played::EDITS) {
            let _ = std::fs::remove_file(PathBuf::from(edits).join(path));
        }
        if self
            .open_levels
            .iter()
            .all(|open| open.path != path || open.file == now)
        {
            return Ok(());
        }
        let new = self.level_apart(path, &now)?;
        let mut open = std::mem::take(&mut self.open_levels);
        let mut done = Ok(());
        let mut again = Vec::new();
        for level in open.iter_mut().filter(|open| open.path == path && open.file != now) {
            let old = self.level_apart(path, &level.file);
            let brought = old.and_then(|old| self.bring_level(level, &old, &new));
            let begins = level.whole || level.root.is_some_and(|root| self.level_name(root).is_some());
            if brought.is_ok() && begins {
                again.push(level.root);
            }
            done = done.and(brought);
            level.file = now.clone();
        }
        self.open_levels = open;
        for root in again {
            self.level_began(path, root, LevelWhy::Reloaded);
        }
        self.report_missing(path, new.missing);
        done.map_err(String::from)
    }

    /// Brings `open` from what its file was, `old`, to what it is, `new`.
    fn bring_level(&mut self, open: &mut OpenLevel, old: &Apart, new: &Apart) -> Result<(), Error> {
        // A prefab that was saved may have brought new parts.
        let links: Vec<(String, Entity)> = (open.entities.iter())
            .filter(|(name, _)| !name.contains('/'))
            .map(|(name, &e)| (name.clone(), e))
            .collect();
        for (name, e) in links {
            if let Some(instance) = Instance::of(&self.world, e) {
                open.entities.extend(instance.members(&name));
            }
        }
        // What was carried out of the level isn't the file's any more.
        let here = |world: &World, open: &OpenLevel, name: &str| {
            let first = name.split('/').next().unwrap_or(name);
            let top = open.entities.get(first).copied();
            top.is_some_and(|top| {
                let level = open.root.map(BelongsToLevel);
                world.is_alive(top) && (level.is_none() || world.get::<BelongsToLevel>(top) == level.as_ref())
            })
        };
        let mut added = Vec::new();
        for (name, _) in new.members.iter().filter(|(name, _)| old.find(name).is_none()) {
            // A part of something the game took away.
            if name.contains('/') && !here(&self.world, open, name) {
                continue;
            }
            let id = name.parse().ok().map(Entity::from_bits).filter(|_| open.whole);
            let e = match id {
                Some(id) if self.world.spawn_at(id, (Spawning,)) => id,
                _ => self.world.spawn((Spawning,)),
            };
            if let Some(id) = id.filter(|id| *id != e) {
                came_back(&mut self.world, id, e);
            }
            if let Some(root) = open.root
                && (!open.whole || !name.contains('/'))
            {
                self.world.insert(e, BelongsToLevel(root));
            }
            open.entities.insert(name.clone(), e);
            added.push(e);
        }
        // The names what goes away had, too: what the world has is compared
        // with what the old file said, which may name them.
        let names = Rc::new(names_of(&open.entities));
        let mut gone = Vec::new();
        for (name, _) in old.members.iter().filter(|(name, _)| new.find(name).is_none()) {
            let there = here(&self.world, open, name);
            gone.extend(open.entities.remove(name).filter(|_| there));
        }

        let poses = Poses::of(&self.world);
        let mut touched: HashMap<Entity, Vec<FileChange>> = HashMap::new();
        let mut kept = Vec::new();
        for (name, from) in &new.members {
            let Some(&e) = open.entities.get(name).filter(|e| self.world.is_alive(**e)) else {
                continue;
            };
            if !here(&self.world, open, name) {
                continue;
            }
            let to = new.content(*from)?;
            let was = old.find(name).map(|e| old.content(e)).transpose()?.unwrap_or_default();
            let mut components: Vec<&String> = was.keys().chain(to.keys()).collect();
            components.sort_unstable();
            components.dedup();
            components.retain(|c| *c != "BelongsToLevel" && was.get(*c) != to.get(*c));
            if components.is_empty() {
                continue;
            }
            let free = placed_by_parent(&new.world, *from).is_none();
            let have = content(&self.world, e, &names, &poses, Place::World)?;
            for component in components {
                let change = FileChange {
                    component: component.clone(),
                    was: was.get(component).cloned(),
                    now: to.get(component).cloned(),
                    at: open.at,
                    free,
                };
                let (value, stays) = change.on(have.get(component));
                if stays {
                    kept.push((e, component.clone()));
                }
                if value.as_ref() != have.get(component) {
                    let placed = !free && component.starts_with("Transform");
                    let put = Entity::with_names(&names, || match value {
                        // The rest of it comes from what it hangs off.
                        Some(value) if placed => self.world.set_json(e, component, value),
                        Some(value) => reflect::put_json(&mut self.world, e, component, value),
                        None => self.world.remove_json(e, component).map(drop),
                    });
                    if let Err(e) = put {
                        ponko_base::say!(Warn in &open.path, "{}: {component} stays as it is: {e}", open.path);
                    }
                }
                touched.entry(e).or_default().push(change);
            }
        }
        for (name, from) in &new.members {
            let (record, parts) = new.record(*from);
            let same = old.find(name).is_some_and(|e| old.record(e) == (record, parts.clone()));
            let Some(&e) = open.entities.get(name).filter(|e| !same && self.world.is_alive(**e)) else {
                continue;
            };
            match record.cloned() {
                Some(record) => drop(self.world.insert(e, record)),
                None => drop(self.world.remove::<PrefabInstance>(e)),
            }
            let parts = parts.map(|names| {
                names
                    .iter()
                    .filter_map(|name| open.entities.get(*name).copied())
                    .collect()
            });
            match parts {
                Some(parts) => drop(self.world.insert(e, PrefabParts(parts))),
                None => drop(self.world.remove::<PrefabParts>(e)),
            }
        }
        for &e in &added {
            self.world.remove::<Spawning>(e);
        }
        let stays: HashSet<Entity> = open.entities.values().copied().collect();
        for &e in &gone {
            // A loose part stays when only the root of its prefab goes.
            if let Some(parts) = self.world.get_mut::<PrefabParts>(e) {
                parts.0.retain(|part| !stays.contains(part));
            }
            self.despawn_with_all(e);
        }
        crate::hierarchy::list_in_order(&mut self.world, added.iter().copied());
        #[cfg(feature = "3d")]
        {
            crate::three::give_terrain_tiles(self, &added)?;
            self.load_characters();
        }
        crate::tilemap::follow_maps(self);
        #[cfg(feature = "3d")]
        crate::blocks::follow(self);
        if let Some(root) = open.root {
            let world = &self.world;
            let ids = new
                .members
                .iter()
                .filter(|(name, _)| !open.whole || !name.contains('/'));
            let ids = ids.filter(|(name, _)| here(world, open, name));
            let entities = ids.filter_map(|(name, id)| Some((id.to_bits(), *open.entities.get(name)?)));
            self.level_file_changed(root, entities.collect(), &gone.iter().copied().collect(), &touched);
        }
        crate::hierarchy::settle(&mut self.world);
        if open.whole {
            self.loaded.extend(added);
            self.bring_resources(&old.world, &new.world)?;
        }
        self.tell_kept(&open.path, &kept);
        Ok(())
    }

    /// Brings the resources of the level that is the world from what its
    /// file had to what it has.
    fn bring_resources(&mut self, old: &World, new: &World) -> Result<(), Error> {
        let of = |world: &World| reflect::with_short_floats(|| reflect::resources_json(world));
        let (was, now, have) = (of(old)?, of(new)?, of(&self.world)?);
        const LOOK: &str = "LevelLook";
        for (name, value) in &now {
            if was.get(name) == Some(value) {
                continue;
            }
            let mut kept = false;
            let to = match (was.get(name), have.get(name)) {
                (Some(was), Some(have)) => both(name, was, value, have, &mut kept),
                _ => value.clone(),
            };
            self.world.set_resource_json(name, to)?;
            if let Ok(value) = self.world.resource_json(name) {
                self.scene_resources.insert(name.clone(), value);
            }
        }
        if was.contains_key(LOOK) && !now.contains_key(LOOK) {
            self.world.remove_resource::<LevelLook>();
        }
        if was.get(LOOK) != now.get(LOOK) {
            self.change_look(0.0, Show::Again);
            #[cfg(feature = "3d")]
            self.follow_bake();
        }
        Ok(())
    }

    /// Says what the file changed and the game has otherwise.
    fn tell_kept(&self, path: &str, kept: &[(Entity, String)]) {
        const SAID: usize = 5;
        for (e, component) in kept.iter().take(SAID) {
            let who = match self.world.get::<EntityName>(*e) {
                Some(name) => name.0.clone(),
                None => format!("entity {}", e.to_bits()),
            };
            ponko_base::say!(Info in path, "{path}: the {component} of {who} stays as the game changed it");
        }
        if kept.len() > SAID {
            ponko_base::say!(Info in path, "{path}: {} more stay as the game changed them", kept.len() - SAID);
        }
    }
}
