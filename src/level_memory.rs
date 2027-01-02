//! Levels that remember what happened in them:
//! [`Ctx::enter_level`](crate::ctx::Ctx::enter_level),
//! [`Ctx::leave_level`](crate::ctx::Ctx::leave_level) and [`LevelMemory`].
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::tilemap::LevelOptions;
//!
//! fn go_down(ctx: &mut Ctx, cave: Entity) -> Result<Entity, Error> {
//!     ctx.leave_level(cave);
//!     // As the player left it, if they were here before.
//!     ctx.enter_level("levels/deeper.tmx", Vec2::ZERO, LevelOptions::default())
//! }
//! ```
//!
//! See [Sprite sheets, animation, tilemaps](https://ponko.dev/guide/tiles.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! An object is known by its level's name and by what the file calls it
//! (Tiled's object id, LDtk's `iid`, a glTF node's path). What a level
//! remembers of it is how it differs from the file, in the form saves use:
//! so a level that was changed in its editor shows the change, and an
//! untouched object costs nothing.
//!
//! World saves work the same way: they leave out what is in the entered
//! levels and hold the memory instead, with the levels that are open. A load
//! opens those again.
#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use ponko_ecs::{Component, Entity, EntityNames, World};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::assets::named::by_data;
use crate::ctx::Ctx;
use crate::d2::Transform as T2;
#[cfg(feature = "3d")]
use crate::d3::Transform as T3;
use crate::error::Error;
use crate::hierarchy::DrawnPoses;
use crate::level_began::LevelWhy;
use crate::look::LevelLook;
use crate::reflect::{self, JsonMap, NotSaved, WorldReflect};
use crate::scene::{FileChange, Placement, PrefabParts, SceneRoot, changes, leave_out_placed, placed_by_parent};
use crate::stand_in::Missing;
use crate::tilemap::{
    ChangedTiles, LevelObject, LevelOptions, LevelRoot, TileMapFile, changed_map_tiles, expect_map_tiles,
};

/// On what belongs to a level: it goes with the level when that is left or
/// despawned, and a level that was [entered](Ctx::enter_level) remembers it.
///
/// The objects of an entered level carry it already. Give it to what the game
/// spawns into a level and should stay there, like dropped loot; without it
/// that stays in the world when the level goes. Take it off an object that
/// is carried out of the level: it is gone there and lives on.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, room: Entity, crate_: Entity, hero_at: Vec2) {
/// ctx.world.spawn((d2::Transform::at(hero_at), BelongsToLevel(room))); // lies there until it is taken
/// ctx.world.remove::<BelongsToLevel>(crate_); // comes along
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Component, Serialize, Deserialize)]
pub struct BelongsToLevel(
    /// The level's root.
    pub Entity,
);

/// What the levels of the game remember, by their names: a resource, made by
/// [`Ctx::enter_level`] and part of world saves. Get it with
/// [`Ctx::level_memory`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelMemory {
    #[serde(default)]
    levels: BTreeMap<String, Remembered>,
}

impl LevelMemory {
    /// Whether the level `name` was left before: it is spawned as it was
    /// then.
    #[must_use]
    pub fn remembers(&self, name: &str) -> bool {
        self.levels.contains_key(name)
    }

    /// The levels it knows, by name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.levels.keys().map(String::as_str)
    }

    /// The level `name` starts over: the next time it is entered it is as
    /// its file has it. `false` if it wasn't remembered. A level that is
    /// open now is remembered again when it is left; one that should start
    /// over now goes with [`Ctx::despawn_level`] first.
    pub fn forget(&mut self, name: &str) -> bool {
        self.levels.remove(name).is_some()
    }

    /// Every level starts over: for a new game.
    pub fn forget_all(&mut self) {
        self.levels.clear();
    }
}

/// What one level remembers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Remembered {
    /// Where it was.
    at: Spot,
    /// In a save: that it was there when the game was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Open>,
    /// What the game changed on its root.
    #[serde(default, skip_serializing_if = "Changed::is_empty")]
    root: Changed,
    /// The objects that aren't as in the file, by what it calls them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    objects: BTreeMap<String, Memory>,
    /// What the game put there, each with its parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    added: Vec<Vec<JsonMap>>,
    /// The cells changed with [`Ctx::set_level_tile`]: layer, cell, tile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tiles: ChangedTiles,
    /// The same of the maps in it ([`TileMapFile`]), by what the memory
    /// calls the entity with the map.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    maps: BTreeMap<String, ChangedTiles>,
    /// The clips the nodes of a glTF level play.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    plays: Value,
}

/// A level that is there while the game is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Open {
    path: String,
    options: LevelOptions,
    /// The entities in it, by the names the memory gives them: what else is
    /// in the save may name them.
    entities: BTreeMap<String, Entity>,
}

/// One object that isn't as in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Memory {
    Gone,
    /// The object and its prefab's parts, by number; the object is 0.
    Changed(BTreeMap<usize, PartMemory>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PartMemory {
    Gone,
    Changed(Changed),
}

/// How an entity differs from what the file makes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Changed {
    /// New values, only the fields that differ.
    #[serde(default, skip_serializing_if = "JsonMap::is_empty")]
    components: JsonMap,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    remove: Vec<String>,
}

impl Changed {
    fn is_empty(&self) -> bool {
        self.components.is_empty() && self.remove.is_empty()
    }
}

/// Where a level is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Spot {
    #[serde(rename = "2d")]
    D2(T2),
    #[cfg(feature = "3d")]
    #[serde(rename = "3d")]
    D3(T3),
}

impl Spot {
    fn placement(self) -> Placement {
        match self {
            Self::D2(t) => t.into(),
            #[cfg(feature = "3d")]
            Self::D3(t) => t.into(),
        }
    }

    /// Moves `e` as a level that goes from `self` to `to`.
    fn carry(self, to: Self, world: &mut World, e: Entity) {
        match (self, to) {
            (Self::D2(from), Self::D2(to)) => {
                if let Some(t) = world.get_mut::<T2>(e) {
                    if (from.rotation, from.scale) == (to.rotation, to.scale) && from.rotation == 0.0 {
                        t.position += to.position - from.position;
                    } else {
                        *t = to.to_world(&from.to_local(t));
                    }
                }
            }
            #[cfg(feature = "3d")]
            (Self::D3(from), Self::D3(to)) => {
                if let Some(t) = world.get_mut::<T3>(e) {
                    *t = crate::attach::compose3d(&to, &crate::attach::relative3d(&from, t));
                }
            }
            #[cfg(feature = "3d")]
            _ => {}
        }
    }
}

/// On the root of a level that was entered.
#[derive(Clone, Debug, Component)]
#[component(no_reflect)]
pub(crate) struct Entered {
    name: String,
    path: String,
    options: LevelOptions,
    objects: Vec<Object>,
    /// The root as it was when the level came.
    before: JsonMap,
}

/// An object of an entered level.
#[derive(Clone, Debug)]
struct Object {
    key: String,
    /// The object and its prefab's parts, each with what the file made it.
    members: Vec<(Entity, JsonMap)>,
    forgets: bool,
    only_gone: bool,
}

/// Components that aren't compared: the engine makes them again.
const GIVEN: [&str; 6] = [
    "NotSaved",
    "GltfNode",
    "Children",
    "PrefabParts",
    "PrefabInstance",
    "BelongsToLevel",
];

/// What the memory calls member `part` of the object `key`.
fn name_of(key: &str, part: usize) -> String {
    if part == 0 {
        format!("@{key}")
    } else {
        format!("@{key}:{part}")
    }
}

/// What the memory calls a level's root.
const ROOT: &str = "@";

/// The object whose name is [`name_of`] this for the things the game added.
fn added_key(i: usize) -> String {
    format!("+{i}")
}

fn entered_or_back(before: bool) -> LevelWhy {
    if before { LevelWhy::CameBack } else { LevelWhy::Entered }
}

fn members_of(world: &World, e: Entity) -> Vec<Entity> {
    let mut members = vec![e];
    if let Some(parts) = world.get::<PrefabParts>(e) {
        members.extend(parts.0.iter().copied().filter(|&p| p != e));
    }
    members
}

/// Where the last tick put what a frame holds at a blend.
struct Poses {
    d2: HashMap<Entity, T2>,
    #[cfg(feature = "3d")]
    d3: HashMap<Entity, T3>,
}

impl Poses {
    fn of(world: &World) -> Self {
        Self {
            d2: DrawnPoses::stepped(world),
            #[cfg(feature = "3d")]
            d3: DrawnPoses::stepped(world),
        }
    }
}

/// # Levels remember
impl Ctx {
    /// Spawns a level that remembers what happens in it: a Tiled or LDtk map
    /// as [`spawn_level_with`](Self::spawn_level_with) does (`at` is a
    /// `Vec2`), a level file of the editor as
    /// [`spawn_scene`](Self::spawn_scene) does, or a `.glb` or `.gltf` file as
    /// [`spawn_prefab`](Self::spawn_prefab) does (`at` is a `Vec3` or a
    /// `d3::Transform`). The first time it is as in the file; after
    /// [`leave_level`](Self::leave_level) it is as it was left. Returns the
    /// level's root.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # use ponko::tilemap::LevelOptions;
    /// # fn through_the_door(ctx: &mut Ctx, room: Entity) -> Result<(), Error> {
    /// ctx.leave_level(room);
    /// let crypt = ctx.enter_level("rooms/crypt.tmx", Vec2::ZERO, LevelOptions::default())?;
    /// # Ok(()) }
    /// ```
    ///
    /// **What it remembers:** which objects are gone, the reflected
    /// components of the others where they aren't as in the file, the tiles
    /// the game [changed](Self::set_level_tile), and what the game put into
    /// the level with [`BelongsToLevel`]. Components that aren't reflected
    /// (those without `Serialize` and `Deserialize`) are as the file, the
    /// prefab and [`Game::level_class`](crate::game::Game::level_class) make
    /// them. What hangs on an object without being a part of its prefab goes
    /// with it and isn't remembered, unless it has `BelongsToLevel` too.
    /// [`LevelOptions::forgets`] and
    /// [`remembers_only_gone`](LevelOptions::remembers_only_gone) say
    /// otherwise for a class.
    ///
    /// **In saves:** a world save has the memory of every level and which
    /// ones are open, and [`load_world`](Self::load_world) opens those again.
    /// There is nothing else to do: the game doesn't enter them, and
    /// components and resources in the save that name the root or something
    /// in the level (an `Entity`) name it afterwards too.
    ///
    /// The level's name is its path, with `#` and the level for an LDtk
    /// project (`"world.ldtk#Crypt"`). Entering one that is open gives the
    /// root it has. For the same file twice at once, name each with
    /// [`enter_level_as`](Self::enter_level_as).
    ///
    /// # Errors
    ///
    /// Those of [`spawn_level`](Self::spawn_level),
    /// [`spawn_scene`](Self::spawn_scene) or [`spawn_prefab`](Self::spawn_prefab). Nothing is spawned then, and what
    /// was remembered stays.
    pub fn enter_level(
        &mut self,
        path: &str,
        at: impl Into<Placement>,
        options: LevelOptions,
    ) -> Result<Entity, Error> {
        let name = match &options.level {
            Some(level) => format!("{path}#{level}"),
            None => path.to_string(),
        };
        self.enter_level_as(&name, path, at, options)
    }

    /// [`enter_level`](Self::enter_level) with a name of its own for what is
    /// remembered: for one file that is several places.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # use ponko::tilemap::LevelOptions;
    /// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
    /// ctx.enter_level_as("left cellar", "rooms/cellar.tmx", vec2(0.0, 0.0), LevelOptions::default())?;
    /// ctx.enter_level_as("right cellar", "rooms/cellar.tmx", vec2(900.0, 0.0), LevelOptions::default())?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`enter_level`](Self::enter_level).
    pub fn enter_level_as(
        &mut self,
        name: &str,
        path: &str,
        at: impl Into<Placement>,
        options: LevelOptions,
    ) -> Result<Entity, Error> {
        if let Some(open) = self.entered_level(name) {
            return Ok(open);
        }
        let memory = self.level_memory().levels.get(name).cloned();
        let (root, _) = self.open_level(name, path, at.into(), options, memory.as_ref())?;
        self.level_began(path, Some(root), entered_or_back(memory.is_some()));
        Ok(root)
    }

    /// Takes a level that was [entered](Self::enter_level) out of the world
    /// and remembers how it is: the next `enter_level` brings it back like
    /// that. `false` if `root` isn't such a level.
    ///
    /// [`despawn_level`](Self::despawn_level) takes it away without
    /// remembering: what happened since it was entered is forgotten.
    pub fn leave_level(&mut self, root: Entity) -> bool {
        let Some((name, memory)) = self.look_at_level(root, false) else {
            return false;
        };
        self.level_memory().levels.insert(name, memory);
        self.despawn_with_all(root);
        true
    }

    /// Goes to a level file of the editor for good: the world becomes
    /// `assets/<path>` as [`load_scene`](Self::load_scene) makes it, with its
    /// look and its camera, and it is as it was when the player left it. For
    /// a game that shows one level at a time.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # use ponko::tilemap::LevelOptions;
    /// # fn through_the_door(ctx: &mut Ctx) -> Result<(), Error> {
    /// ctx.go_to_level("levels/crypt.json", LevelOptions::default())?;
    /// // Later: the chests that were opened are open, and the player stands
    /// // at the door it went through.
    /// ctx.go_to_level("levels/village.json", LevelOptions::default())?;
    /// # Ok(()) }
    /// ```
    ///
    /// It [leaves](Self::leave_level) every level that is open, so they are
    /// remembered as [`enter_level`](Self::enter_level) says, and enters this
    /// one. What the game spawned is gone, unless it had [`BelongsToLevel`]:
    /// that waits in its level. Resources
    /// stay, as with `load_scene`. For a new game, call
    /// [`forget_levels`](Self::forget_levels) first.
    ///
    /// # Errors
    ///
    /// Those of [`load_scene`](Self::load_scene). The world and the memory
    /// stay as they are then.
    pub fn go_to_level(&mut self, path: &str, options: LevelOptions) -> Result<(), Error> {
        let mut memory = self.level_memory().clone();
        for (root, _) in self.entered_levels() {
            if let Some((name, level)) = self.look_at_level(root, false) {
                memory.levels.insert(name, level);
            }
        }
        let path = &*self.load_scene_file(path, LevelLook::fade(0.0))?;
        let was = memory.levels.get(path).cloned();
        *self.level_memory() = memory;
        // What its file has; a map's tiles and the like come with those.
        let file = self.read_scene_json(path)?;
        let ids = file["entities"].as_array().into_iter().flatten();
        let ids = ids.filter_map(|item| item["entity"].as_u64());
        let of_file: Vec<(u64, Entity)> = ids
            .map(|id| (id, Entity::from_bits(id)))
            .filter(|&(_, e)| self.world.is_alive(e))
            .collect();
        let entered = Entered {
            name: path.to_string(),
            path: path.to_string(),
            options,
            objects: Vec::new(),
            before: JsonMap::new(),
        };
        let root = self.world.spawn((SceneRoot::of(path, of_file.clone()), entered));
        for (_, e) in of_file {
            self.world.insert(e, BelongsToLevel(root));
        }
        self.watch_objects(root);
        self.recall(root, was.as_ref());
        self.loaded_level_root(root);
        self.level_began(path, Some(root), entered_or_back(was.is_some()));
        Ok(())
    }

    /// For a new game: takes every [entered](Self::enter_level) level out of
    /// the world and forgets what the levels remember. The next one is as in
    /// its file.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # use ponko::tilemap::LevelOptions;
    /// # fn new_game(ctx: &mut Ctx) -> Result<(), Error> {
    /// ctx.forget_levels();
    /// ctx.go_to_level("levels/village.json", LevelOptions::default())?;
    /// # Ok(()) }
    /// ```
    pub fn forget_levels(&mut self) {
        for (root, _) in self.entered_levels() {
            self.despawn_with_all(root);
        }
        self.level_memory().forget_all();
    }

    /// The root of the [entered](Self::enter_level) level called `name` (its
    /// path, or the name [`enter_level_as`](Self::enter_level_as) gave it), if
    /// it is open.
    #[must_use]
    pub fn entered_level(&self, name: &str) -> Option<Entity> {
        self.entered_levels()
            .into_iter()
            .find(|(_, n)| n == name)
            .map(|(e, _)| e)
    }

    /// What the [entered](Self::enter_level) level at `root` is called: its
    /// path, or the name [`enter_level_as`](Self::enter_level_as) gave it.
    #[must_use]
    pub fn level_name(&self, root: Entity) -> Option<&str> {
        self.world.get::<Entered>(root).map(|level| level.name.as_str())
    }

    /// What the game's levels remember, to
    /// [`forget`](LevelMemory::forget) it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn new_game(ctx: &mut Ctx) {
    /// ctx.level_memory().forget_all();
    /// # }
    /// ```
    pub fn level_memory(&mut self) -> &mut LevelMemory {
        if self.world.get_resource::<LevelMemory>().is_none() {
            self.world.reflect_resource::<LevelMemory>();
            self.world.insert_resource(LevelMemory::default());
        }
        self.world.resource_mut::<LevelMemory>()
    }

    fn entered_levels(&self) -> Vec<(Entity, String)> {
        let q = self.world.query_ref::<(Entity, &Entered)>();
        let mut open: Vec<(Entity, String)> = q.iter().map(|(e, level)| (e, level.name.clone())).collect();
        open.sort_unstable_by_key(|(e, _)| e.to_bits());
        open
    }

    /// The roots of the entered levels, with the files they are from.
    pub(crate) fn entered_files(&self) -> Vec<(Entity, String)> {
        let open = self.entered_levels().into_iter();
        open.filter_map(|(root, _)| Some((root, self.world.get::<Entered>(root)?.path.clone())))
            .collect()
    }

    /// Spawns level `name` as `memory` has it; gives its root and the
    /// entities in it by the names the memory gives them.
    fn open_level(
        &mut self,
        name: &str,
        path: &str,
        at: Placement,
        options: LevelOptions,
        memory: Option<&Remembered>,
    ) -> Result<(Entity, BTreeMap<String, Entity>), Error> {
        // A `.json` file is one of the engine's own levels or a Tiled map.
        let scene = match path.to_ascii_lowercase().ends_with(".json") {
            true => Some(self.read_scene_json(path)?).filter(reflect::is_world_save),
            false => None,
        };
        let root = if let Some(scene) = scene {
            self.spawn_scene_json(path, &scene, at)?
        } else if crate::scene::is_gltf(path) {
            #[cfg(feature = "3d")]
            if let Some(memory) = memory
                && let Placement::Position3(_) | Placement::D3(_) = at
            {
                let at = match at {
                    Placement::D3(at) => at,
                    Placement::Position3(at) => T3::at(at),
                    _ => T3::default(),
                };
                self.expect_gltf(path, at, &memory.plays);
            }
            self.spawn_prefab(path, at)?
        } else {
            let at = match at {
                Placement::Position2(at) => at,
                Placement::D2(at) => at.position,
                #[cfg(feature = "3d")]
                _ => {
                    return Err(Error::new(
                        crate::error::ErrorKind::Unsupported,
                        "a map is a 2D level: place it with a Vec2",
                    )
                    .with_path(path));
                }
            };
            self.spawn_level_with(path, at, options.clone())?
        };
        let entered = Entered {
            name: name.to_string(),
            path: path.to_string(),
            options,
            objects: Vec::new(),
            before: JsonMap::new(),
        };
        self.world.insert(root, entered);
        self.watch_objects(root);
        self.log_level_tiles(root);
        let entities = self.recall(root, memory);
        Ok((root, entities))
    }

    /// The objects of the level at `root`: what its file calls them, and the
    /// names a class can have.
    fn file_objects(&self, root: Entity) -> Vec<(String, Vec<String>, Entity)> {
        let mut out: Vec<(String, Vec<String>, Entity)> = Vec::new();
        if let Some(level) = self.world.get::<LevelRoot>(root) {
            for &e in &level.entities {
                if let Some(o) = self.world.get::<LevelObject>(e) {
                    out.push((o.key(), vec![o.class.clone(), o.name.clone()], e));
                }
            }
        }
        out.extend(self.scene_objects(root));
        #[cfg(feature = "3d")]
        for (path, prefab, e) in self.gltf_objects(root) {
            let node = path.rsplit('/').next().unwrap_or(&path).to_string();
            let mut classes = vec![node];
            classes.extend(prefab);
            out.push((path, classes, e));
        }
        // A file without ids: told apart by their order.
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (key, ..) in &mut out {
            let n = seen.entry(key.clone()).or_default();
            *n += 1;
            if *n > 1 {
                *key = format!("{key}~{n}");
            }
        }
        out
    }

    /// Notes the objects of the level just spawned at `root`, as the file
    /// made them. Those it knows already keep their note.
    pub(crate) fn watch_objects(&mut self, root: Entity) {
        let Some(mut entered) = self.world.get::<Entered>(root).cloned() else {
            return;
        };
        let mut known: HashMap<Entity, Object> = std::mem::take(&mut entered.objects)
            .into_iter()
            .filter_map(|o| Some((o.members.first()?.0, o)))
            .collect();
        let found = self.file_objects(root);
        let mut names = EntityNames::ids();
        names.insert(ROOT, root);
        for (key, _, e) in &found {
            for (i, m) in members_of(&self.world, *e).into_iter().enumerate() {
                names.insert(name_of(key, i), m);
            }
        }
        let names = Rc::new(names);
        let poses = Poses::of(&self.world);
        for (key, classes, e) in found {
            let named = |list: &[String]| {
                let class = |c: &String| !c.is_empty() && list.contains(c);
                classes.iter().any(class)
            };
            let object = known.remove(&e).unwrap_or_else(|| Object {
                forgets: named(&entered.options.forgets),
                only_gone: named(&entered.options.remembers_only_gone),
                members: Vec::new(),
                key: String::new(),
            });
            let object = if object.members.is_empty() {
                let members = members_of(&self.world, e).into_iter();
                let members = members.map(|m| (m, self.state_of(m, &names, &poses))).collect();
                Object { key, members, ..object }
            } else {
                object
            };
            for (m, _) in &object.members {
                self.world.insert(*m, NotSaved);
            }
            self.world.insert(e, BelongsToLevel(root));
            entered.objects.push(object);
        }
        if entered.before.is_empty() {
            entered.before = self.state_of(root, &names, &poses);
        }
        self.world.insert(root, entered);
    }

    /// The prefab that `object` of the [entered](Self::enter_level) level at
    /// `root` is one of changed: notes its new parts as their file made them.
    pub(crate) fn prefab_parts_changed(&mut self, root: Entity, object: Entity) {
        let Some(mut entered) = self.world.get::<Entered>(root).cloned() else {
            return;
        };
        let mut names = EntityNames::ids();
        names.insert(ROOT, root);
        for o in &entered.objects {
            for (i, m) in members_of(&self.world, o.members[0].0).into_iter().enumerate() {
                names.insert(name_of(&o.key, i), m);
            }
        }
        let names = Rc::new(names);
        let poses = Poses::of(&self.world);
        let Some(o) = entered.objects.iter_mut().find(|o| o.members[0].0 == object) else {
            return;
        };
        let mut known: HashMap<Entity, JsonMap> = std::mem::take(&mut o.members).into_iter().collect();
        for m in members_of(&self.world, object) {
            let state = known.remove(&m).unwrap_or_else(|| {
                self.world.insert(m, NotSaved);
                self.state_of(m, &names, &poses)
            });
            o.members.push((m, state));
        }
        self.world.insert(root, entered);
    }

    /// The reflected components of `e` that are compared, naming what is in
    /// the level by `names`.
    fn state_of(&mut self, e: Entity, names: &Rc<EntityNames>, poses: &Poses) -> JsonMap {
        let world = &self.world;
        let all = reflect::with_short_floats(|| Entity::with_names(names, || world.entity_json(e)));
        let mut out = match all {
            Ok(Value::Object(map)) => map,
            Ok(_) => JsonMap::new(),
            Err(error) => {
                // One that can't be written: the others are remembered.
                let mut map = JsonMap::new();
                for name in world.reflected_components() {
                    let one = reflect::with_short_floats(|| Entity::with_names(names, || world.get_json(e, name)));
                    if let Ok(value) = one {
                        map.insert(name.to_string(), value);
                    }
                }
                self.level_classes
                    .say_once(format!("a level doesn't remember it: {error}"));
                map
            }
        };
        let world = &self.world;
        let mut put = |name: &str, value: Option<Value>| {
            if let Some(value) = value
                && let Some(slot) = out.get_mut(name)
            {
                *slot = value;
            }
        };
        let short = |f: &dyn Fn() -> Option<Value>| reflect::with_short_floats(f);
        put("Transform2D", short(&|| reflect::to_json(poses.d2.get(&e)?).ok()));
        #[cfg(feature = "3d")]
        put("Transform3D", short(&|| reflect::to_json(poses.d3.get(&e)?).ok()));
        // The picture of the season isn't the object's.
        if let Some(image) = crate::tilemap::own_image(world, e)
            && let Some(texture) = out.get_mut("Sprite").and_then(|s| s.get_mut("texture"))
        {
            *texture = image.into();
        }
        for name in GIVEN {
            out.remove(name);
        }
        leave_out_placed(placed_by_parent(world, e), &mut out);
        out
    }

    /// How the entered level at `root` is now, and its name. `for_save`: with
    /// what opens it again.
    fn look_at_level(&mut self, root: Entity, for_save: bool) -> Option<(String, Remembered)> {
        let entered = self.world.get::<Entered>(root)?.clone();
        let here = |world: &World, e: Entity| world.get::<BelongsToLevel>(e) == Some(&BelongsToLevel(root));
        let of_file: BTreeSet<Entity> = entered
            .objects
            .iter()
            .flat_map(|o| o.members.iter().map(|m| m.0))
            .collect();
        let mut added: Vec<Entity> = self
            .world
            .query::<(Entity, &BelongsToLevel)>()
            .include_disabled()
            .iter()
            .filter(|(e, of)| of.0 == root && !of_file.contains(e))
            .map(|(e, _)| e)
            .collect();
        added.sort_unstable_by_key(|e| e.to_bits());
        let added: Vec<Vec<Entity>> = added.into_iter().map(|e| members_of(&self.world, e)).collect();

        let mut entities: BTreeMap<String, Entity> = BTreeMap::from([(ROOT.to_string(), root)]);
        for o in entered.objects.iter().filter(|o| here(&self.world, o.members[0].0)) {
            for (i, (e, _)) in o.members.iter().enumerate() {
                entities.insert(name_of(&o.key, i), *e);
            }
        }
        for (n, members) in added.iter().enumerate() {
            for (i, &e) in members.iter().enumerate() {
                entities.insert(name_of(&added_key(n), i), e);
            }
        }
        let mut names = EntityNames::ids();
        for (name, &e) in &entities {
            names.insert(name.as_str(), e);
        }
        let names = Rc::new(names);
        let poses = Poses::of(&self.world);

        let mut objects = BTreeMap::new();
        for o in &entered.objects {
            let first = o.members[0].0;
            if !here(&self.world, first) {
                if self.world.is_alive(first) {
                    // Carried out of the level: the world's from now on, or
                    // that of the level it was put into, which saves it.
                    let level = self.world.get::<BelongsToLevel>(first).map(|l| l.0);
                    if !level.is_some_and(|l| self.world.has::<Entered>(l)) {
                        for (e, _) in &o.members {
                            self.world.remove::<NotSaved>(*e);
                        }
                    }
                    self.let_go_of_object(root, first);
                }
                if !o.forgets {
                    objects.insert(o.key.clone(), Memory::Gone);
                }
                continue;
            }
            if o.forgets || o.only_gone {
                continue;
            }
            let mut parts = BTreeMap::new();
            for (i, (e, before)) in o.members.iter().enumerate() {
                if !self.world.is_alive(*e) {
                    parts.insert(i, PartMemory::Gone);
                    continue;
                }
                let changed = self.changed(*e, before, &names, &poses);
                if !changed.is_empty() {
                    parts.insert(i, PartMemory::Changed(changed));
                }
            }
            if !parts.is_empty() {
                objects.insert(o.key.clone(), Memory::Changed(parts));
            }
        }
        let mut changed = self.changed(root, &entered.before, &names, &poses);
        for place in ["Transform2D", "Transform3D"] {
            changed.components.remove(place);
        }
        let mut things = Vec::new();
        for members in &added {
            let states = members.iter().map(|&e| {
                self.world.insert(e, NotSaved);
                self.state_of(e, &names, &poses)
            });
            things.push(states.collect());
        }
        let forgets: BTreeSet<Entity> = entered
            .objects
            .iter()
            .filter(|o| o.forgets)
            .flat_map(|o| o.members.iter().map(|m| m.0))
            .collect();
        let maps: BTreeMap<String, ChangedTiles> = entities
            .iter()
            .filter(|(_, e)| self.world.has::<TileMapFile>(**e) && !forgets.contains(e))
            .map(|(name, &e)| (name.clone(), changed_map_tiles(self, e)))
            .filter(|(_, tiles)| !tiles.is_empty())
            .collect();
        #[cfg(feature = "3d")]
        let plays = self.gltf_plays(root);
        #[cfg(not(feature = "3d"))]
        let plays = Value::Null;
        let memory = Remembered {
            at: self.spot(root),
            open: for_save.then(|| Open {
                path: entered.path.clone(),
                options: entered.options.clone(),
                entities,
            }),
            root: changed,
            objects,
            added: things,
            tiles: self.changed_level_tiles(root),
            maps,
            plays,
        };
        Some((entered.name, memory))
    }

    fn changed(&mut self, e: Entity, before: &JsonMap, names: &Rc<EntityNames>, poses: &Poses) -> Changed {
        let now = self.state_of(e, names, poses);
        match Entity::with_names(names, || changes(&self.world, before, &now, None)) {
            Ok(c) => Changed {
                components: c.components,
                remove: c.remove,
            },
            Err(_) => Changed {
                components: now,
                remove: Vec::new(),
            },
        }
    }

    /// Where the level at `root` was put.
    fn spot(&self, root: Entity) -> Spot {
        #[cfg(feature = "3d")]
        if let Some(t) = self.world.get::<T3>(root) {
            return Spot::D3(*t);
        }
        let t = self.world.get::<T2>(root).copied().unwrap_or_default();
        if self.world.has::<SceneRoot>(root) {
            return Spot::D2(t);
        }
        let offset = self
            .world
            .get::<LevelRoot>(root)
            .map_or(glam::Vec2::ZERO, |l| l.ldtk_offset);
        Spot::D2(T2::at(t.position - offset))
    }

    /// The object `e` isn't the level's any more.
    fn let_go_of_object(&mut self, root: Entity, e: Entity) {
        if let Some(level) = self.world.get_mut::<LevelRoot>(root) {
            level.entities.retain(|&o| o != e);
        }
        if let Some(scene) = self.world.get_mut::<SceneRoot>(root) {
            scene.let_go(e);
        }
        #[cfg(feature = "3d")]
        self.let_go_of_node(root, e);
    }

    /// Brings the level just spawned at `root` to what `memory` has; gives
    /// the entities in it by their names.
    fn recall(&mut self, root: Entity, memory: Option<&Remembered>) -> BTreeMap<String, Entity> {
        let Some(entered) = self.world.get::<Entered>(root).cloned() else {
            return BTreeMap::new();
        };
        let mut entities = BTreeMap::from([(ROOT.to_string(), root)]);
        for o in &entered.objects {
            for (i, (e, _)) in o.members.iter().enumerate() {
                entities.insert(name_of(&o.key, i), *e);
            }
        }
        let Some(memory) = memory else {
            return entities;
        };
        if let Ok(json) = serde_json::to_value(memory)
            && let Err(e) = self.load_assets_named(&json, Missing::StandsIn)
        {
            ponko_base::say!(Warn, "level {}: {e}", entered.name);
        }
        for (n, members) in memory.added.iter().enumerate() {
            for i in 0..members.len() {
                let e = self.world.spawn((NotSaved,));
                entities.insert(name_of(&added_key(n), i), e);
            }
        }
        let mut names = EntityNames::ids();
        // What is gone, or not in the file any more, is nobody.
        for (key, object) in &memory.objects {
            let parts = match object {
                Memory::Gone => 0,
                Memory::Changed(parts) => parts.keys().max().copied().unwrap_or(0),
            };
            for i in 0..=parts {
                names.insert(name_of(key, i), Entity::NOBODY);
            }
        }
        for (name, &e) in &entities {
            names.insert(name.as_str(), e);
        }
        let names = Rc::new(names);
        let to = self.spot(root);
        let mut gone = Vec::new();
        for o in &entered.objects {
            match memory.objects.get(&o.key) {
                _ if o.forgets => {}
                Some(Memory::Gone) => gone.push(o.members[0].0),
                Some(Memory::Changed(parts)) if !o.only_gone => {
                    for (i, (e, _)) in o.members.iter().enumerate() {
                        match parts.get(&i) {
                            Some(PartMemory::Gone) => gone.push(*e),
                            Some(PartMemory::Changed(c)) => self.put_back(*e, c, &names, (memory.at, to)),
                            None => {}
                        }
                    }
                }
                _ => {}
            }
        }
        for (n, members) in memory.added.iter().enumerate() {
            for (i, components) in members.iter().enumerate() {
                let e = entities[&name_of(&added_key(n), i)];
                let all = Changed {
                    components: components.clone(),
                    remove: Vec::new(),
                };
                self.put_back(e, &all, &names, (to, to));
                if memory.at != to {
                    memory.at.carry(to, &mut self.world, e);
                }
                if i == 0 {
                    self.world.insert(e, BelongsToLevel(root));
                    let parts: Vec<Entity> = (1..members.len())
                        .map(|i| entities[&name_of(&added_key(n), i)])
                        .collect();
                    if !parts.is_empty() {
                        self.world.insert(e, PrefabParts(parts));
                    }
                }
            }
        }
        self.put_back(root, &memory.root, &names, (to, to));
        for e in gone {
            self.despawn_with_all(e);
        }
        self.bring_level_tiles(root, &memory.tiles);
        crate::hierarchy::settle(&mut self.world);
        entities.retain(|_, e| self.world.is_alive(*e));
        // Their maps come at the start of the next frame.
        for (name, tiles) in &memory.maps {
            if let Some(&e) = entities.get(name) {
                expect_map_tiles(self, e, tiles);
            }
        }
        entities
    }

    /// Puts what was remembered of `e` on it, from a level that was at `from`
    /// into one that is at `to`.
    fn put_back(&mut self, e: Entity, changed: &Changed, names: &Rc<EntityNames>, (from, to): (Spot, Spot)) {
        let moved = from != to && placed_by_parent(&self.world, e).is_none();
        if moved {
            to.carry(from, &mut self.world, e);
        }
        for name in &changed.remove {
            let _ = self.world.remove_json(e, name);
        }
        for (name, value) in &changed.components {
            let set = Entity::with_names(names, || self.world.set_json(e, name, value.clone()));
            if let Err(error) = set {
                self.level_classes
                    .say_once(format!("a level remembers a {name} that doesn't fit any more: {error}"));
            }
        }
        if moved {
            from.carry(to, &mut self.world, e);
        }
    }

    /// Runs `save`, with what the open levels are now in the memory it
    /// writes.
    pub(crate) fn with_levels_noted<R>(&mut self, save: impl FnOnce(&mut Self) -> R) -> R {
        let open = self.entered_levels();
        if open.is_empty() {
            return save(self);
        }
        let mut before = Vec::new();
        for (root, _) in open {
            if let Some((name, memory)) = self.look_at_level(root, true) {
                let was = self.level_memory().levels.insert(name.clone(), memory);
                before.push((name, was));
            }
        }
        let out = save(self);
        let levels = &mut self.level_memory().levels;
        for (name, was) in before {
            match was {
                Some(was) => drop(levels.insert(name, was)),
                None => drop(levels.remove(&name)),
            }
        }
        out
    }

    /// Before the world is replaced by `save`: one that has the memory needs
    /// it reflected to load.
    pub(crate) fn levels_before_world_load(&mut self, save: &Value) {
        if save["resources"].get("LevelMemory").is_some() {
            self.world.reflect_resource::<LevelMemory>();
        }
    }

    /// After the world was replaced by `save`: opens the levels that were
    /// open in it.
    pub(crate) fn open_saved_levels(&mut self, save: &Value) {
        if save["resources"].get("LevelMemory").is_none() {
            return;
        }
        let Some(memory) = self.world.get_resource_mut::<LevelMemory>() else {
            return;
        };
        let mut open = Vec::new();
        for (name, level) in &mut memory.levels {
            if let Some(o) = level.open.take() {
                open.push((name.clone(), level.clone(), o));
            }
        }
        let mut now: HashMap<Entity, Entity> = HashMap::new();
        for (name, level, was) in open {
            match by_data(|| self.open_level(&name, &was.path, level.at.placement(), was.options, Some(&level))) {
                Ok((_, entities)) => {
                    let pairs = was.entities.iter();
                    now.extend(pairs.filter_map(|(name, old)| Some((*old, *entities.get(name)?))));
                }
                Err(e) => ponko_base::say!(
                    Error,
                    "the save has the level {name:?} open, which can't be spawned: {e}"
                ),
            }
        }
        if !now.is_empty() {
            self.name_anew(save, &now);
        }
    }

    /// What in `save` names an entity of `now` names the one it is now.
    fn name_anew(&mut self, save: &Value, now: &HashMap<Entity, Entity>) {
        fn names_one(value: &Value, of: &HashMap<Entity, Entity>) -> bool {
            match value {
                Value::Number(n) => n.as_u64().is_some_and(|n| of.contains_key(&Entity::from_bits(n))),
                Value::Array(list) => list.iter().any(|v| names_one(v, of)),
                Value::Object(map) => map.values().any(|v| names_one(v, of)),
                _ => false,
            }
        }
        let empty = Vec::new();
        for item in save["entities"].as_array().unwrap_or(&empty) {
            let (Some(id), Some(components)) = (item["entity"].as_u64(), item["components"].as_object()) else {
                continue;
            };
            for (name, value) in components.iter().filter(|(_, value)| names_one(value, now)) {
                let e = Entity::from_bits(id);
                let _ = Entity::with_remap(now, || reflect::put_json(&mut self.world, e, name, value.clone()));
            }
        }
        for (name, value) in save["resources"].as_object().into_iter().flatten() {
            if name != "LevelMemory" && names_one(value, now) {
                let _ = Entity::with_remap(now, || self.world.set_resource_json(name, value.clone()));
            }
        }
    }

    /// The file of the level at `root` was saved, and the world has what
    /// changed in it: `entities` are those of the file now, by their ids,
    /// `gone` those that aren't in it any more, and `touched` what is
    /// different in the others. What the level remembers is what the game
    /// did, not this.
    pub(crate) fn level_file_changed(
        &mut self,
        root: Entity,
        entities: Vec<(u64, Entity)>,
        gone: &HashSet<Entity>,
        touched: &HashMap<Entity, Vec<FileChange>>,
    ) {
        if let Some(scene) = self.world.get_mut::<SceneRoot>(root) {
            scene.set_entities(entities);
        }
        let Some(mut entered) = self.world.get::<Entered>(root).cloned() else {
            return;
        };
        entered.objects.retain(|o| !gone.contains(&o.members[0].0));
        for (e, before) in entered.objects.iter_mut().flat_map(|o| &mut o.members) {
            for change in touched.get(e).into_iter().flatten() {
                match change.on(before.get(&change.component)).0 {
                    Some(value) => drop(before.insert(change.component.clone(), value)),
                    None => drop(before.remove(&change.component)),
                }
            }
        }
        // One that has other parts now is noted anew, but for what is known.
        let mut known: HashMap<Entity, JsonMap> = HashMap::new();
        let world = &self.world;
        entered.objects.retain(|o| {
            let e = o.members[0].0;
            let same = !world.is_alive(e) || members_of(world, e).into_iter().eq(o.members.iter().map(|m| m.0));
            if !same {
                known.extend(o.members.iter().cloned());
            }
            same
        });
        let was = entered.objects.clone();
        self.world.insert(root, entered);
        self.watch_objects(root);
        if let Some(entered) = self.world.get_mut::<Entered>(root) {
            // What the game took away or carried out, which isn't found.
            let found: HashSet<Entity> = entered.objects.iter().map(|o| o.members[0].0).collect();
            let missing = was.into_iter().filter(|o| !found.contains(&o.members[0].0));
            entered.objects.extend(missing);
            for (e, before) in entered.objects.iter_mut().flat_map(|o| &mut o.members) {
                if let Some(was) = known.remove(e) {
                    *before = was;
                }
            }
        }
    }

    /// Spawns with `again` the parts of the entered level at `root` from its
    /// changed file, and keeps what happened in it.
    pub(crate) fn respawn_entered(&mut self, root: Entity, again: impl FnOnce(&mut Self)) {
        let memory = self.look_at_level(root, false);
        let tiles = changed_map_tiles(self, root);
        again(self);
        if self.world.has::<TileMapFile>(root) {
            // A map in a level: what changed in it stays too.
            self.log_level_tiles(root);
            expect_map_tiles(self, root, &tiles);
        }
        if let Some((_, memory)) = memory {
            if let Some(entered) = self.world.get_mut::<Entered>(root) {
                entered.objects.clear();
            }
            self.watch_objects(root);
            self.log_level_tiles(root);
            self.recall(root, Some(&memory));
        }
    }
}
