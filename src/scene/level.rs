//! Levels: scene files whose prefab instances are links, not copies.
//!
//! **Loading** puts a level together in a scratch world beside the game's:
//! its prefabs are spawned there with what the level changes on them, and
//! the result, plain entities with ids of their own, replaces the world the
//! way any save does. A level that doesn't load changes nothing.
//!
//! **Saving** goes the other way: each instance is compared with its prefab
//! as it is spawned in a scratch world, and only what differs is written.
//! The file being written over says the rest: the order of the entities,
//! the values nothing changed (as somebody typed them), and what the engine
//! doesn't know (the editor's notes), so a level that didn't change is
//! written back byte for byte.
//!
//! **Hot reload** is both: what an instance changes on the old file is
//! found, put on the new one, and the entities brought to that.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ponko_ecs::{Entity, EntityNames, World};
use serde_json::{Map, Value, json};

use super::prefab::{self, Members, PartChange, PrefabEntry, PrefabFile, PrefabFiles, Spawner, Spawning, part_name};
use super::{PARENT_LINKS, PrefabParts, link_target, text};
use crate::ctx::Ctx;
use crate::d2::Transform as T2;
#[cfg(feature = "3d")]
use crate::d3::Transform as T3;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::{DrawnPoses, PrefabInstance, WorldHierarchy};
use crate::reflect::{self, WorldReflect};
use crate::stand_in::Missing;

/// Components that spawning and the file's own order give again: never in a
/// level or a prefab file.
const GIVEN: [&str; 4] = ["PrefabParts", "PrefabInstance", "Children", "FromLevel"];

/// How far two transforms may be apart and still be the same: a part's is
/// worked out from its root's, with rounding.
const CLOSE: f64 = 1e-4;

type Components = Map<String, Value>;

fn bad(message: String) -> Error {
    Error::new(ErrorKind::Json, message)
}

/// A world beside the game's to put entities together in. Its ids are ones
/// no file and no game has.
struct Scratch {
    world: World,
    next: u32,
}

impl Scratch {
    fn new(world: &World) -> Self {
        Self {
            world: reflect::scratch(world),
            next: 0,
        }
    }

    /// Runs `f` with a [`Spawner`] into this world.
    fn spawn<R>(&mut self, files: &PrefabFiles, f: impl FnOnce(&mut Spawner, &mut World) -> R) -> R {
        const GENERATION: u64 = 0xFFFF_FF00;
        let next = &mut self.next;
        let mut new = |world: &mut World| {
            let e = Entity::from_bits(GENERATION << 32 | u64::from(*next));
            *next += 1;
            world.spawn_at(e, (Spawning,));
            e
        };
        f(&mut Spawner::new(files, &mut new), &mut self.world)
    }
}

/// Entities by the names one file gives them.
fn named<'a>(members: impl IntoIterator<Item = &'a (String, Entity)>) -> Rc<EntityNames> {
    Rc::new(names_of(members.into_iter().map(|(name, e)| (name, e))))
}

pub(super) fn names_of<'a>(members: impl IntoIterator<Item = (&'a String, &'a Entity)>) -> EntityNames {
    let mut names = EntityNames::default();
    for (name, e) in members {
        names.insert(name.as_str(), *e);
    }
    names
}

// ---- loading ----------------------------------------------------------------

/// A level read and put together, to replace the world with.
pub(super) struct Loaded {
    /// As [`WorldReflect::save`] writes a world.
    pub(super) world: Value,
    /// Changes to parts that are gone from their prefab.
    pub(super) missing: Vec<String>,
    /// The ids of `world`, with what the file calls each: `12`, or
    /// `12/wheel` for a part of the prefab it links to.
    pub(super) names: Vec<(u64, String)>,
}

impl Ctx {
    /// Puts the level `level` (a file's JSON) together: its links become
    /// their prefabs' entities, with ids of their own.
    pub(super) fn expand_level(&mut self, level: &Value) -> Result<Loaded, Error> {
        let mut out = Loaded {
            world: level.clone(),
            missing: Vec::new(),
            names: Vec::new(),
        };
        let list = level["entities"].as_array().map_or(&[][..], Vec::as_slice);
        if level["format"] == "ponko-world" && list.iter().any(|item| item.get("prefab").is_some()) {
            // Migrated first: its values are read under the current names.
            let level = reflect::migrate_save(&self.world, level)?;
            let list = level["entities"].as_array().map_or(&[][..], Vec::as_slice);
            let entries = prefab::parse_entries(list).map_err(bad)?;
            for path in entries.iter().filter_map(|e| e.prefab.as_deref()) {
                self.read_prefab_files(path)?;
            }
            self.load_assets_named(&level, Missing::StandsIn)?;
            out.world = level.clone().into_owned();
            let mut scratch = Scratch::new(&self.world);
            let (groups, missing) = scratch.spawn(&self.assets.prefabs, |spawner, world| {
                let groups = spawner.entries(world, &entries)?;
                spawner.compose(world);
                Ok::<_, Error>((groups, std::mem::take(&mut spawner.missing)))
            })?;
            out.missing = missing;
            for (entry, members) in entries.iter().zip(&groups) {
                if let Some(path) = &entry.prefab {
                    let record = instance_record(path, &self.assets.prefabs, entry, members)?;
                    scratch.world.insert(members[0].1, record);
                }
            }
            out.names = write_expanded(&mut scratch.world, &entries, &groups, &mut out.world)?;
        } else {
            let ids = list.iter().filter_map(|item| item["entity"].as_u64());
            out.names = ids.map(|id| (id, id.to_string())).collect();
        }
        order_children(&mut out.world);
        Ok(out)
    }
}

/// The [`PrefabInstance`] of a link's root: the parts it has, and those of
/// its prefab `path` it doesn't.
fn instance_record(
    path: &str,
    files: &PrefabFiles,
    entry: &PrefabEntry,
    members: &Members,
) -> Result<PrefabInstance, Error> {
    let link = &members[0].0;
    let parts: Vec<String> = members[1..]
        .iter()
        .filter_map(|(name, _)| part_name(link, name).map(str::to_string))
        .collect();
    let mut gone = Vec::new();
    if entry.parts.iter().any(|p| p.gone) {
        let have: HashSet<&str> = parts.iter().map(String::as_str).collect();
        gone = part_names(files, path)?;
        gone.retain(|name| !have.contains(name.as_str()));
    }
    Ok(PrefabInstance::of(path, parts, gone))
}

/// The names of the parts prefab `path` spawns, in order: worked out from
/// the files alone.
fn part_names(files: &PrefabFiles, path: &str) -> Result<Vec<String>, Error> {
    fn members(files: &PrefabFiles, path: &str, depth: usize, out: &mut Vec<String>) -> Result<(), Error> {
        let file = files.get(path).filter(|_| depth <= 16).ok_or_else(|| {
            Error::new(ErrorKind::NotFound, "the prefab wasn't read, or includes itself").with_path(path)
        })?;
        for entry in &file.entries {
            let name = entry.name();
            let Some(inner) = &entry.prefab else {
                out.push(name);
                continue;
            };
            let mut all = Vec::new();
            members(files, inner, depth + 1, &mut all)?;
            // Parts taken off here aren't parts. What hung off them is only
            // known by spawning; naming it does no harm.
            let gone = |part: &str| entry.parts.iter().any(|p| p.gone && p.part == part);
            out.push(name.clone());
            out.extend(all[1..].iter().filter(|p| !gone(p)).map(|p| format!("{name}/{p}")));
        }
        Ok(())
    }
    let mut out = Vec::new();
    members(files, path, 0, &mut out)?;
    out.remove(0);
    Ok(out)
}

/// Writes the entities of a level put together in `world` into `level`,
/// instead of its links: what the file gives an id keeps it, parts get the
/// next free ones. Gives the ids with the names in the file.
fn write_expanded(
    world: &mut World,
    entries: &[PrefabEntry],
    groups: &[Members],
    level: &mut Value,
) -> Result<Vec<(u64, String)>, Error> {
    let by_name = named(groups.iter().flatten());
    let highest = entries.iter().filter_map(|e| Some(e.id?.index())).max().unwrap_or(0);
    let mut next = u64::from(highest);
    let mut ids = EntityNames::ids();
    let mut order = Vec::new();
    let mut given = Vec::new();
    for (entry, members) in entries.iter().zip(groups) {
        for (i, &(ref name, e)) in members.iter().enumerate() {
            let id = match entry.id {
                Some(id) if i == 0 => id.to_bits(),
                _ => {
                    next += 1;
                    next
                }
            };
            ids.insert(id.to_string(), e);
            order.push((id, e));
            given.push((id, name.clone()));
        }
    }
    let ids = Rc::new(ids);
    // Resources may name parts too.
    if let Some(Value::Object(resources)) = level.get_mut("resources") {
        for (name, value) in resources {
            Entity::with_names(&by_name, || world.set_resource_json(name, value.take()))?;
            *value = Entity::with_names(&ids, || world.resource_json(name))?;
        }
    }
    let entities = Entity::with_names(&ids, || {
        order
            .iter()
            .map(|&(id, e)| Ok(json!({ "entity": id, "components": world.entity_json(e)? })))
            .collect::<Result<Vec<_>, Error>>()
    })?;
    level["entities"] = Value::Array(entities);
    Ok(given)
}

/// The entity that `components` of a save hang theirs off, by its id.
fn parent_id(components: &Value) -> Option<u64> {
    ["Attached", "Attached3D"]
        .iter()
        .find_map(|link| components.get(link)?.get("to")?.as_u64())
}

/// Lists every attached entity of `save` with its parent's children, in the
/// order of the file, after those a list already names.
fn order_children(save: &mut Value) {
    let Some(Value::Array(entities)) = save.get_mut("entities") else {
        return;
    };
    let mut children: HashMap<u64, Vec<u64>> = HashMap::new();
    for item in entities.iter() {
        if let (Some(parent), Some(id)) = (parent_id(&item["components"]), item["entity"].as_u64()) {
            children.entry(parent).or_default().push(id);
        }
    }
    for item in entities {
        let Some(mut list) = item["entity"].as_u64().and_then(|id| children.remove(&id)) else {
            continue;
        };
        let Some(Value::Object(components)) = item.get_mut("components") else {
            continue;
        };
        let have = components.entry("Children").or_insert_with(|| json!([]));
        if let Value::Array(have) = have {
            let listed: HashSet<u64> = have.iter().filter_map(Value::as_u64).collect();
            list.retain(|id| !listed.contains(id));
            have.extend(list.into_iter().map(Value::from));
        }
    }
}

// ---- comparing ----------------------------------------------------------------

/// Whether two values are the same; `near`: numbers within [`CLOSE`].
fn same(a: &Value, b: &Value, near: bool) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if near => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= CLOSE * x.abs().max(y.abs()).max(1.0),
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b, near)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| same(a, b, near)))
        }
        _ => a == b,
    }
}

/// [`same`] for component `name`: transforms are worked out, and rounded.
pub(super) fn same_component(name: &str, a: &Value, b: &Value) -> bool {
    same(a, b, ["Transform2D", "Transform3D"].contains(&name))
}

/// What to give a component that is `from` for it to be `to`: only the
/// fields that differ, where objects keep all their keys.
fn difference(name: &str, from: &Value, to: &Value) -> Value {
    match (from, to) {
        (Value::Object(a), Value::Object(b)) if a.keys().all(|k| b.contains_key(k)) => b
            .iter()
            .filter(|(k, v)| a.get(*k).is_none_or(|old| !same_component(name, old, v)))
            .map(|(k, v)| {
                (
                    k.clone(),
                    a.get(k).map_or_else(|| v.clone(), |old| difference(name, old, v)),
                )
            })
            .collect::<Map<_, _>>()
            .into(),
        _ => to.clone(),
    }
}

/// What an entity has beyond, or without, what its prefab gives it.
#[derive(Default)]
pub(crate) struct Changes {
    pub(crate) components: Components,
    pub(crate) remove: Vec<String>,
}

/// The changes that turn `from` into `to`. Where `before` (a file's changes
/// that gave `gave`) still says what `to` has, it is kept as it is written.
pub(crate) fn changes(
    world: &World,
    from: &Components,
    to: &Components,
    before: Option<(&Components, &[String], &Components)>,
) -> Result<Changes, Error> {
    let mut out = Changes::default();
    let empty = Components::new();
    let (typed, removed, gave) = before.unwrap_or((&empty, &[], &empty));
    let mut names: Vec<&String> = from
        .keys()
        .chain(to.keys())
        .chain(typed.keys())
        .chain(removed)
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        let (Some(new), old) = (to.get(name), from.get(name)) else {
            // Kept if the file removes what the prefab doesn't have any more.
            if from.contains_key(name) || removed.contains(name) {
                out.remove.push(name.clone());
            }
            continue;
        };
        let was_removed = removed.contains(name);
        if let Some(typed) = typed.get(name)
            && gave.get(name).is_some_and(|gave| same_component(name, gave, new))
        {
            out.components.insert(name.clone(), typed.clone());
            if was_removed {
                out.remove.push(name.clone());
            }
            continue;
        }
        let Some(old) = old else {
            // Needed with something the changes give, and given with it.
            let implied = gave.get(name).is_some_and(|gave| same_component(name, gave, new));
            if !implied || was_removed {
                out.components.insert(name.clone(), new.clone());
            }
            continue;
        };
        if same_component(name, old, new) {
            continue;
        }
        let patch = difference(name, old, new);
        if same_component(name, &reflect::merged(world, name, old, &patch)?, new) {
            out.components.insert(name.clone(), patch);
        } else {
            // Merging can't take a key away: replaced whole.
            out.remove.push(name.clone());
            out.components.insert(name.clone(), new.clone());
        }
    }
    Ok(out)
}

/// The transform `t` relative to `r`'s: the inverse of [`super::compose`].
fn relative(world: &World, e: Entity, root: Entity, poses: &Poses, components: &mut Components) {
    if let (Some(r), Some(t)) = (poses.of2d(world, root), poses.of2d(world, e))
        && let Ok(v) = reflect::to_json(&rounded2d(super::relative2d(&r, &t)))
    {
        components.insert("Transform2D".into(), v);
    }
    #[cfg(feature = "3d")]
    if let (Some(r), Some(t)) = (poses.of3d(world, root), poses.of3d(world, e))
        && let Ok(v) = reflect::to_json(&rounded3d(super::relative3d(&r, &t)))
    {
        components.insert("Transform3D".into(), v);
    }
}

/// `v` without the noise of working it out.
fn round(v: f32) -> f32 {
    let r = ((f64::from(v) * 1e5).round() / 1e5) as f32;
    // Not -0.0 either.
    if v.abs() < 1e4 { r + 0.0 } else { v }
}

pub(super) fn rounded2d(t: T2) -> T2 {
    T2 {
        position: t.position.map(round),
        rotation: round(t.rotation),
        scale: t.scale.map(round),
    }
}

#[cfg(feature = "3d")]
pub(super) fn rounded3d(t: T3) -> T3 {
    T3 {
        position: t.position.map(round),
        rotation: glam::Quat::from_array(t.rotation.to_array().map(round)),
        scale: t.scale.map(round),
    }
}

/// Where the last tick put what a frame holds where it drew it.
#[derive(Default)]
pub(super) struct Poses {
    d2: HashMap<Entity, T2>,
    #[cfg(feature = "3d")]
    d3: HashMap<Entity, T3>,
}

impl Poses {
    pub(super) fn of(world: &World) -> Self {
        Self {
            d2: DrawnPoses::stepped(world),
            #[cfg(feature = "3d")]
            d3: DrawnPoses::stepped(world),
        }
    }

    fn of2d(&self, world: &World, e: Entity) -> Option<T2> {
        self.d2.get(&e).or_else(|| world.get::<T2>(e)).copied()
    }

    #[cfg(feature = "3d")]
    fn of3d(&self, world: &World, e: Entity) -> Option<T3> {
        self.d3.get(&e).or_else(|| world.get::<T3>(e)).copied()
    }
}

/// How an entity's transforms are written.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// As it stands. What its parent works out for it is left out.
    World,
    /// Relative to that entity, the root of the prefab file being written.
    From(Entity),
    /// Relative to that entity, the root of the prefab it is a part of.
    /// What its parent works out for it is left out.
    PartOf(Entity),
    /// The root of a prefab file: at the origin.
    Origin,
}

/// The components of `e` as a file has them, naming entities by `names`.
pub(super) fn content(
    world: &World,
    e: Entity,
    names: &Rc<EntityNames>,
    poses: &Poses,
    place: Place,
) -> Result<Components, Error> {
    reflect::with_short_floats(|| {
        let Value::Object(mut out) = Entity::with_names(names, || world.entity_json(e))? else {
            return Ok(Components::new());
        };
        out.retain(|name, _| !GIVEN.contains(&name.as_str()));
        // What it is hidden or disabled by above it isn't its own.
        for name in ["Hidden", "Disabled"] {
            if let Some(switch) = out.get_mut(name) {
                if switch["itself"] == json!(true) {
                    *switch = json!({ "itself": true });
                } else {
                    out.remove(name);
                }
            }
        }
        match place {
            Place::World | Place::Origin => {
                if let Some(t) = poses.d2.get(&e)
                    && let Some(slot) = out.get_mut("Transform2D")
                {
                    *slot = reflect::to_json(t).map_err(bad)?;
                }
                #[cfg(feature = "3d")]
                if let Some(t) = poses.d3.get(&e)
                    && let Some(slot) = out.get_mut("Transform3D")
                {
                    *slot = reflect::to_json(t).map_err(bad)?;
                }
            }
            Place::From(root) | Place::PartOf(root) => relative(world, e, root, poses, &mut out),
        }
        match place {
            Place::From(_) => {}
            Place::Origin => {
                let origins = [
                    ("Transform2D", json!([0.0, 0.0])),
                    ("Transform3D", json!([0.0, 0.0, 0.0])),
                ];
                for (name, origin) in origins {
                    if let Some(t) = out.get_mut(name) {
                        t["position"] = origin;
                    }
                }
            }
            Place::World | Place::PartOf(_) => leave_out_placed(placed_by_parent(world, e), &mut out),
        }
        Ok(out)
    })
}

/// Says which references of `e` prefab `path` can't keep: to entities that
/// aren't `inside` it.
fn tell_dropped(world: &World, path: &str, e: Entity, inside: &HashSet<Entity>) -> Result<(), Error> {
    let mut components = world.entity_json(e)?;
    if let Value::Object(map) = &mut components {
        // What it hangs off goes without a word, and its parts are given.
        map.retain(|name, _| !GIVEN.contains(&name.as_str()) && link_target(world, e, name).is_none());
    }
    crate::assets::drop_references(world, path, e, inside, &mut components);
    Ok(())
}

/// The transform of `e` that its parent works out every tick, if it has one.
pub(crate) fn placed_by_parent(world: &World, e: Entity) -> Option<&'static str> {
    if world.has::<crate::attach::Attached>(e) {
        return Some("Transform2D");
    }
    #[cfg(feature = "3d")]
    if world.has::<crate::attach::Attached3D>(e) {
        return Some("Transform3D");
    }
    None
}

/// Takes out of `components` what a parent works out for them
/// ([`placed_by_parent`]): moving the parent mustn't change its children's
/// lines.
pub(crate) fn leave_out_placed(placed: Option<&str>, components: &mut Components) {
    if let Some(name) = placed
        && let Some(Value::Object(t)) = components.get_mut(name)
    {
        // An `Attached` entity has its own scale.
        t.retain(|field, _| name == "Transform2D" && field == "scale");
    }
}

/// A prefab instance in the game's world: its root, and its parts by name.
pub(super) struct Instance {
    root: Entity,
    path: String,
    parts: Vec<(String, Entity)>,
    gone: Vec<String>,
}

impl Instance {
    /// The instance `root` is the root of. None if it isn't one, or if its
    /// parts can't be told apart any more ([`PrefabParts`] was changed).
    pub(super) fn of(world: &World, root: Entity) -> Option<Self> {
        let record = world.get::<PrefabInstance>(root)?;
        let parts = world.get::<PrefabParts>(root).map_or(&[][..], |p| &p.0);
        if parts.len() != record.parts.len() {
            return None;
        }
        Some(Self {
            root,
            path: record.path.clone(),
            parts: record
                .parts
                .iter()
                .cloned()
                .zip(parts.iter().copied())
                .filter(|(_, e)| world.is_alive(*e))
                .collect(),
            gone: record
                .parts
                .iter()
                .zip(parts)
                .filter(|(_, e)| !world.is_alive(**e))
                .map(|(name, _)| name)
                .chain(&record.gone)
                .cloned()
                .collect(),
        })
    }

    /// Its entities as a file that links to it under id `link` names them.
    pub(super) fn members(&self, link: &str) -> Members {
        let parts = self.parts.iter().map(|(name, e)| (format!("{link}/{name}"), *e));
        std::iter::once((link.to_string(), self.root)).chain(parts).collect()
    }
}

/// A prefab spawned in a scratch world for one link, its transforms still
/// relative to its roots.
struct Fresh {
    members: Members,
    names: Rc<EntityNames>,
    /// For each part, the root of the prefab it is a part of, by name.
    roots: HashMap<String, String>,
}

impl Fresh {
    fn spawn(scratch: &mut Scratch, files: &PrefabFiles, entry: PrefabEntry) -> Result<Self, Error> {
        scratch.spawn(files, |spawner, world| {
            let members = spawner.entries(world, &[entry])?.remove(0);
            Ok(Self::of(members, &spawner.relative))
        })
    }

    fn of(members: Members, relative: &[(Entity, Entity)]) -> Self {
        let names = named(&members);
        let name = |e: Entity| names.name(e).map(str::to_string);
        Self {
            roots: relative
                .iter()
                .filter_map(|&(part, root)| Some((name(part)?, name(root)?)))
                .collect(),
            names,
            members,
        }
    }
}

/// What a file already says about a link, and the entities that gives.
struct Before<'a> {
    entry: &'a PrefabEntry,
    names: &'a Rc<EntityNames>,
}

/// The entry that links to `instance` under `link` (its id in the file),
/// with what differs from its prefab. `names` are those of the game's
/// entities in the file, `place` where the root goes.
#[allow(clippy::too_many_arguments)]
fn link_entry(
    world: &World,
    scratch: &mut Scratch,
    files: &PrefabFiles,
    instance: &Instance,
    link: Entity,
    names: &Rc<EntityNames>,
    poses: &Poses,
    place: Place,
    before: Option<Before>,
) -> Result<PrefabEntry, Error> {
    let bare = PrefabEntry {
        id: Some(link),
        prefab: Some(instance.path.clone()),
        ..PrefabEntry::default()
    };
    let fresh = Fresh::spawn(scratch, files, bare.clone())?;
    let gone: HashSet<&str> = instance.gone.iter().map(String::as_str).collect();
    if !gone.is_empty() {
        // Without them the others name what is above them.
        let is_gone = |name: &str| part_name(&fresh.members[0].0, name).is_some_and(|part| gone.contains(part));
        let there = fresh.members.iter().map(|m| m.1);
        point_above(&mut scratch.world, there, &with_above(&fresh.members, is_gone))?;
    }
    let old = before.as_ref().map(|b| b.entry);
    let mut out = PrefabEntry {
        extra: old.map(|b| b.extra.clone()).unwrap_or_default(),
        ..bare
    };
    let still = Poses::default();
    // What the file's own changes gave the entity it calls `name`.
    let gave = |scratch: &Scratch, name: &str| -> Result<Components, Error> {
        match before.as_ref().and_then(|b| Some((b.names, b.names.get(name)?))) {
            Some((names, e)) => content(&scratch.world, e, names, &still, Place::World),
            None => Ok(Components::new()),
        }
    };

    let link_name = &fresh.members[0].0;
    let mut from = content(&scratch.world, fresh.members[0].1, &fresh.names, &still, Place::World)?;
    let to = content(world, instance.root, names, poses, place)?;
    let mut given = gave(scratch, link_name)?;
    if matches!(place, Place::World) {
        let placed = placed_by_parent(world, instance.root);
        leave_out_placed(placed, &mut from);
        leave_out_placed(placed, &mut given);
    }
    let known = old.map(|b| (&b.components, &b.remove[..], &given));
    let root = changes(world, &from, &to, known)?;
    (out.components, out.remove) = (root.components, root.remove);
    // A level always says where an instance stands.
    if matches!(place, Place::World) {
        for name in ["Transform2D", "Transform3D"] {
            let typed = old.and_then(|b| b.components.get(name));
            if let Some(position) = to.get(name).and_then(|t| t.get("position"))
                && (typed.is_none() || typed != out.components.get(name))
                && let Value::Object(t) = out.components.entry(name).or_insert_with(|| json!({}))
            {
                t.insert("position".into(), position.clone());
            }
        }
    }

    let live: HashMap<&str, Entity> = instance.parts.iter().map(|(n, e)| (n.as_str(), *e)).collect();
    let mut parts: Vec<PartChange> = Vec::new();
    let mut seen = HashSet::new();
    for (name, e) in &fresh.members[1..] {
        let Some(part) = part_name(link_name, name) else {
            continue;
        };
        seen.insert(part);
        let was = old.and_then(|b| b.parts.iter().find(|p| p.part == part));
        let Some(&here) = live.get(part) else {
            // With what it hangs off, it goes by itself.
            let parent = PARENT_LINKS
                .iter()
                .find_map(|l| fresh.names.name(link_target(&scratch.world, *e, l)?))
                .and_then(|parent| part_name(link_name, parent));
            let with_parent = parent.is_some_and(|p| gone.contains(p) && !live.contains_key(p));
            if gone.contains(part) && (!with_parent || was.is_some_and(|w| w.gone)) {
                parts.push(PartChange {
                    part: part.to_string(),
                    gone: true,
                    ..was.cloned().unwrap_or_default()
                });
            }
            continue;
        };
        let mut from = content(&scratch.world, *e, &fresh.names, &still, Place::World)?;
        let root = fresh.roots.get(name).and_then(|root| match part_name(link_name, root) {
            Some(root) => live.get(root).copied(),
            None => Some(instance.root),
        });
        let to = content(world, here, names, poses, root.map_or(Place::World, Place::PartOf))?;
        let mut given = gave(scratch, name)?;
        leave_out_placed(placed_by_parent(world, here), &mut from);
        leave_out_placed(placed_by_parent(world, here), &mut given);
        let known = was.filter(|w| !w.gone).map(|w| (&w.components, &w.remove[..], &given));
        let change = changes(world, &from, &to, known)?;
        if !change.components.is_empty() || !change.remove.is_empty() {
            parts.push(PartChange {
                part: part.to_string(),
                components: change.components,
                remove: change.remove,
                gone: false,
            });
        }
    }
    // Changes to parts the prefab lost stay: the part may come back.
    if let Some(old) = old {
        parts.extend(old.parts.iter().filter(|p| !seen.contains(p.part.as_str())).cloned());
    }
    out.parts = parts;
    Ok(out)
}

// ---- saving ----------------------------------------------------------------

/// The level a save writes over: what it says, and what that gives.
struct Base {
    level: Value,
    entries: Vec<PrefabEntry>,
    names: Rc<EntityNames>,
}

impl Ctx {
    /// The level at `path`, or else the one the world was loaded from, put
    /// together in `scratch`; none if there is none that still loads.
    fn base_level(&mut self, path: &str, scratch: &mut Scratch) -> Option<Base> {
        let read = |ctx: &Ctx, path: &str| {
            let (_, text) = ctx.assets.read_text(path).ok()?;
            let level: Value = serde_json::from_str(&text).ok()?;
            reflect::is_world_save(&level).then_some(level)
        };
        let level = read(self, path).or_else(|| read(self, self.scene_file.as_deref()?))?;
        let level = reflect::migrate_save(&self.world, &level).ok()?.into_owned();
        let entries = prefab::parse_entries(level["entities"].as_array()?).ok()?;
        for path in entries.iter().filter_map(|e| e.prefab.as_deref()) {
            self.read_prefab_files(path).ok()?;
        }
        let groups = scratch
            .spawn(&self.assets.prefabs, |spawner, world| spawner.entries(world, &entries))
            .ok()?;
        Some(Base {
            names: named(groups.iter().flatten()),
            level,
            entries,
        })
    }

    /// The instances of the world whose prefab can be read, by their root.
    /// One that can't be is saved whole.
    fn instances(&mut self) -> HashMap<Entity, Instance> {
        let roots: Vec<Entity> = self
            .world
            .query::<(Entity, &PrefabInstance)>()
            .include_disabled()
            .iter()
            .map(|(e, _)| e)
            .collect();
        let mut out = HashMap::with_capacity(roots.len());
        let mut parts = HashSet::new();
        for root in roots {
            let Some(instance) = Instance::of(&self.world, root) else {
                continue;
            };
            if let Err(e) = self.read_prefab_files(&instance.path) {
                ponko_base::say!(Warn, "an instance of {} is saved as a copy: {e}", instance.path);
                continue;
            }
            parts.extend(instance.parts.iter().map(|p| p.1));
            out.insert(root, instance);
        }
        // An instance that is a part of another is written with that one.
        out.retain(|root, _| !parts.contains(root));
        out
    }

    /// The work of [`save_scene`](Self::save_scene): the level's JSON.
    pub(super) fn level_json(&mut self, path: &str) -> Result<Value, Error> {
        let mut scratch = Scratch::new(&self.world);
        let base = self.base_level(path, &mut scratch);
        let instances = self.instances();
        let world = &self.world;
        let (entities, left) = reflect::entities_to_save(world);
        let poses = Poses::of(world);

        let ids = Ids::of(world, &entities);
        let mut names = EntityNames::default();
        let mut parts = HashSet::new();
        for &e in &entities {
            names.insert(ids.of_entity(e).to_bits().to_string(), e);
        }
        let saved: HashSet<Entity> = entities.iter().copied().collect();
        for (root, instance) in instances.iter().filter(|(root, _)| saved.contains(root)) {
            for (name, e) in &instance.members(&ids.of_entity(*root).to_bits().to_string())[1..] {
                names.insert(name.as_str(), *e);
                parts.insert(*e);
            }
        }
        let names = Rc::new(names);

        let still = Poses::default();
        let old: HashMap<Entity, &PrefabEntry> = base
            .iter()
            .flat_map(|b| &b.entries)
            .filter_map(|e| Some((e.id?, e)))
            .collect();
        let mut items: HashMap<Entity, Value> = HashMap::with_capacity(entities.len());
        for &e in entities.iter().filter(|e| !parts.contains(e)) {
            let id = ids.of_entity(e);
            let known = old.get(&id).copied().zip(base.as_ref().map(|b| &b.names));
            let entry = if let Some(instance) = instances.get(&e) {
                let before = known
                    .filter(|(entry, _)| entry.prefab.as_ref() == Some(&instance.path))
                    .map(|(entry, names)| Before { entry, names });
                let files = &self.assets.prefabs;
                link_entry(
                    world,
                    &mut scratch,
                    files,
                    instance,
                    id,
                    &names,
                    &poses,
                    Place::World,
                    before,
                )?
            } else {
                let known = known.filter(|(entry, _)| entry.prefab.is_none());
                let to = content(world, e, &names, &poses, Place::World)?;
                let gave = match known.and_then(|(_, names)| Some((names, names.get(&id.to_bits().to_string())?))) {
                    Some((names, e)) => content(&scratch.world, e, names, &still, Place::World)?,
                    None => Components::new(),
                };
                let before = known.map(|(entry, _)| (&entry.components, &[][..], &gave));
                PrefabEntry {
                    id: Some(id),
                    components: changes(world, &Components::new(), &to, before)?.components,
                    extra: known.map(|(entry, _)| entry.extra.clone()).unwrap_or_default(),
                    ..PrefabEntry::default()
                }
            };
            if entry.prefab.is_some() || !entry.components.is_empty() {
                items.insert(e, entry.to_json());
            }
        }

        let ids_in_file = base.iter().flat_map(|b| &b.entries).filter_map(|e| e.id);
        let mut order: Vec<Entity> = ids_in_file.map(|id| ids.entity(id)).collect();
        let listed: HashSet<Entity> = order.iter().copied().collect();
        order.extend(entities.iter().copied().filter(|e| !listed.contains(e)));
        order.retain(|e| items.contains_key(e));
        order_siblings(world, &mut order);
        let list: Vec<Value> = order.iter().filter_map(|e| items.remove(e)).collect();

        let resources = level_resources(world, &mut scratch, base.as_ref(), &names, &self.scene_resources)?;
        let mut level = base.map_or_else(|| json!({}), |b| b.level);
        level["format"] = "ponko-world".into();
        level["version"] = 1.into();
        level["entities"] = Value::Array(list);
        if let Value::Object(level) = &mut level {
            level.remove("not_saved");
            if resources.is_empty() {
                level.remove("resources");
            } else {
                level.insert("resources".into(), Value::Object(resources));
            }
            if let Some(version) = reflect::game_version(world) {
                level.insert(reflect::GAME_VERSION.into(), version.into());
            }
        }
        reflect::report_not_saved(world, left);
        Ok(level)
    }
}

/// What entities are called in a level's file, where that isn't their id: an
/// undone delete brings an entity back under a new id, and the file mustn't
/// show it.
#[derive(Default)]
struct CameBack {
    /// The id in the file by the entity that has it now.
    ids: HashMap<Entity, Entity>,
    /// The load they are from: the next one makes them old.
    load: u64,
}

/// Tells the next save of the level that `now` is what `was` was, until it
/// was despawned.
pub(crate) fn came_back(world: &mut World, was: Entity, now: Entity) {
    let load = reflect::world_loads(world);
    if world.get_resource::<CameBack>().is_none_or(|c| c.load != load) {
        world.insert_resource(CameBack {
            load,
            ..CameBack::default()
        });
    }
    let back = world.resource_mut::<CameBack>();
    let id = back.ids.remove(&was).unwrap_or(was);
    back.ids.insert(now, id);
}

/// The entity that has the id `id` in the level's file.
pub(super) fn entity_with_id(world: &World, id: Entity) -> Entity {
    let back = world.get_resource::<CameBack>();
    let back = back.filter(|c| c.load == reflect::world_loads(world));
    let now = back.and_then(|c| c.ids.iter().find(|(e, was)| **was == id && world.is_alive(**e)));
    now.map_or(id, |(e, _)| *e)
}

/// Both ways of [`CameBack`], for the entities being saved.
struct Ids {
    ids: HashMap<Entity, Entity>,
    entities: HashMap<Entity, Entity>,
}

impl Ids {
    fn of(world: &World, entities: &[Entity]) -> Self {
        let back = world
            .get_resource::<CameBack>()
            .filter(|c| c.load == reflect::world_loads(world));
        let ids: HashMap<Entity, Entity> = back.map_or_else(HashMap::new, |c| {
            let saved = entities.iter().filter_map(|e| Some((*e, *c.ids.get(e)?)));
            saved.collect()
        });
        let entities = ids.iter().map(|(e, id)| (*id, *e)).collect();
        Self { ids, entities }
    }

    fn of_entity(&self, e: Entity) -> Entity {
        self.ids.get(&e).copied().unwrap_or(e)
    }

    fn entity(&self, id: Entity) -> Entity {
        self.entities.get(&id).copied().unwrap_or(id)
    }
}

/// Puts the children of each parent in `order` in the order the parent has
/// them, in the places they take up together.
fn order_siblings(world: &World, order: &mut [Entity]) {
    let mut at: HashMap<Entity, Vec<usize>> = HashMap::new();
    for (i, &e) in order.iter().enumerate() {
        if let Some(parent) = world.parent(e) {
            at.entry(parent).or_default().push(i);
        }
    }
    for (parent, places) in at.into_iter().filter(|(_, places)| places.len() > 1) {
        let rank: HashMap<Entity, usize> = world.children(parent).enumerate().map(|(i, e)| (e, i)).collect();
        let mut children: Vec<Entity> = places.iter().map(|&i| order[i]).collect();
        children.sort_by_key(|e| rank.get(e).copied().unwrap_or(usize::MAX));
        for (i, e) in places.into_iter().zip(children) {
            order[i] = e;
        }
    }
}

/// The resources a level is saved with: as the file has them where they
/// didn't change, without those it doesn't have that are as they were when
/// it was loaded (`loaded`). How the player looks around now isn't the
/// level's: a camera rig stays only where the file has one.
fn level_resources(
    world: &World,
    scratch: &mut Scratch,
    base: Option<&Base>,
    names: &Rc<EntityNames>,
    loaded: &Components,
) -> Result<Components, Error> {
    let mut out = reflect::with_short_floats(|| Entity::with_names(names, || reflect::resources_json(world)))?;
    let typed = base.and_then(|base| base.level.get("resources").and_then(Value::as_object));
    out.retain(|name, _| reflect::is_saved_resource(world, name) || typed.is_some_and(|t| t.contains_key(name)));
    #[cfg(feature = "3d")]
    out.retain(|name, _| !crate::camera::rigs3d::is_rig(name) || typed.is_some_and(|t| t.contains_key(name)));
    let Some(base) = base else { return Ok(out) };
    out.retain(|name, value| {
        let Some(typed) = typed.and_then(|r| r.get(name)) else {
            return loaded.get(name) != world.resource_json(name).ok().as_ref();
        };
        let gave = Entity::with_names(&base.names, || {
            scratch.world.set_resource_json(name, typed.clone())?;
            reflect::with_short_floats(|| scratch.world.resource_json(name))
        });
        if gave.is_ok_and(|gave| gave == *value) {
            *value = typed.clone();
        }
        true
    });
    Ok(out)
}

// ---- prefab files ------------------------------------------------------------

/// An entity of a prefab file being saved.
enum Unit {
    Own(Entity),
    Link(Instance),
}

impl Unit {
    fn root(&self) -> Entity {
        match self {
            Unit::Own(e) => *e,
            Unit::Link(instance) => instance.root,
        }
    }
}

impl Ctx {
    /// The work of [`save_prefab`](Self::save_prefab).
    pub(super) fn write_prefab(&mut self, e: Entity, path: &str) -> Result<(), Error> {
        // Its error names the entity.
        self.world.entity_json(e)?;
        let instances = self.instances();
        // The file as it is, if there is one: its ids stay with their parts.
        let old = self
            .read_prefab_files(path)
            .is_ok()
            .then(|| self.assets.prefabs[path].clone());
        for instance in instances.values().filter(|i| i.root != e || i.path != path) {
            if (instance.root == e || self.hangs_off(instance.root, e))
                && prefab::uses(&self.assets.prefabs, &instance.path, path)
            {
                return Err(Error::new(
                    ErrorKind::Invalid,
                    format!("it holds an instance of {}, which includes {path}: the prefabs would include each other in a loop", instance.path),
                )
                .with_path(path));
            }
        }

        let own = instances.get(&e).filter(|i| i.path == path && old.is_some());
        let hung = super::prefab_members(&self.world, e);
        let (file, members) = self.prefab_from(path, e, own, old.as_deref(), &instances, &hung)?;
        let json = file.to_json();
        crate::assets::write_asset(path, text::write(&json).as_bytes())?;
        // As it will be read: spawning it now is spawning it later.
        let file = Rc::new(PrefabFile::parse(&json).map_err(bad)?);
        self.assets.prefabs.insert(path.to_string(), file.clone());
        if own.is_some() {
            // Its parts are the file's entities now.
            let parts = members[1..].iter().map(|(name, _)| name.clone()).collect();
            self.world.insert(e, PrefabInstance::of(path, parts, Vec::new()));
            if members.len() > 1 {
                self.world
                    .insert(e, PrefabParts(members[1..].iter().map(|m| m.1).collect()));
            } else {
                self.world.remove::<PrefabParts>(e);
            }
        }
        if let Some(old) = old.filter(|old| *old != file) {
            self.update_instances(path, old, own.map(|_| e))?;
        }
        Ok(())
    }

    /// The prefab file of `e` and `hung`, what is saved with it (`e`
    /// first), and those entities by their names in the file. `own`: `e` as
    /// an instance of the file that is there, `old`.
    fn prefab_from(
        &self,
        path: &str,
        e: Entity,
        own: Option<&Instance>,
        old: Option<&PrefabFile>,
        instances: &HashMap<Entity, Instance>,
        hung: &[Entity],
    ) -> Result<(PrefabFile, Members), Error> {
        let (units, next) = self.prefab_units(e, own, old, instances, hung);
        let mut members = Members::new();
        for (id, unit) in &units {
            let id = id.to_bits().to_string();
            match unit {
                Unit::Own(e) => members.push((id, *e)),
                Unit::Link(instance) => members.extend(instance.members(&id)),
            }
        }
        let mut names = names_of(members.iter().map(|(name, e)| (name, e)));
        names.only_these();
        let names = Rc::new(names);
        let inside: HashSet<Entity> = members.iter().map(|m| m.1).collect();
        let world = &self.world;
        for &e in &inside {
            tell_dropped(world, path, e, &inside)?;
        }
        let poses = Poses::of(world);
        let mut scratch = Scratch::new(world);
        let mut entries = Vec::with_capacity(units.len());
        for (id, unit) in &units {
            let was = old.iter().flat_map(|f| &f.entries).find(|e| e.id == Some(*id));
            let place = if unit.root() == e {
                Place::Origin
            } else {
                Place::From(e)
            };
            let mut entry = match unit {
                Unit::Own(e) => PrefabEntry {
                    id: Some(*id),
                    components: content(world, *e, &names, &poses, place)?,
                    ..PrefabEntry::default()
                },
                Unit::Link(instance) => {
                    let files = &self.assets.prefabs;
                    link_entry(world, &mut scratch, files, instance, *id, &names, &poses, place, None)?
                }
            };
            entry.components.retain(|name, _| {
                // Where it is spawned again there is no such entity.
                link_target(world, unit.root(), name).is_none_or(|to| inside.contains(&to))
            });
            entry.extra = was.map(|w| w.extra.clone()).unwrap_or_default();
            entries.push(entry);
        }

        let mut file = PrefabFile {
            entries,
            next_id: Some(next),
            extra: old.map(|f| f.extra.clone()).unwrap_or_default(),
        };
        let was_tree = old.is_some_and(|f| f.entries[0].id.is_some());
        if let [only] = &mut file.entries[..]
            && only.prefab.is_none()
            && !was_tree
        {
            only.id = None;
            file.next_id = None;
        }
        Ok((file, members))
    }

    /// Whether `e` is saved with `root` as a prefab.
    fn hangs_off(&self, e: Entity, root: Entity) -> bool {
        super::prefab_members(&self.world, root).contains(&e)
    }

    /// The entities of a prefab file saved from `e`, root first, with their
    /// ids, and the id after those. `own`: `e` as an instance of the file
    /// that was there, `old`, whose entities keep their ids.
    fn prefab_units(
        &self,
        e: Entity,
        own: Option<&Instance>,
        old: Option<&PrefabFile>,
        instances: &HashMap<Entity, Instance>,
        members: &[Entity],
    ) -> (Vec<(Entity, Unit)>, u64) {
        let world = &self.world;
        let mut next = old.map_or(1, PrefabFile::next_id);
        let mut units: Vec<(Entity, Unit)> = Vec::new();
        let mut done: HashSet<Entity> = HashSet::new();
        if let (Some(own), Some(old)) = (own, old) {
            for (i, entry) in old.entries.iter().enumerate() {
                let name = entry.name();
                let find = |name: &str| own.parts.iter().find(|p| p.0 == name).map(|p| p.1);
                let Some(root) = (if i == 0 { Some(e) } else { find(&name) }) else {
                    continue;
                };
                let id = entry.id.unwrap_or_else(|| {
                    next += 1;
                    Entity::from_bits(next - 1)
                });
                let unit = match &entry.prefab {
                    None => Unit::Own(root),
                    Some(inner) => {
                        let inside = |(part, e): &(String, Entity)| Some((part_name(&name, part)?.to_string(), *e));
                        let was_gone = |part: &str| entry.parts.iter().any(|p| p.gone && p.part == part);
                        let all = part_names(&self.assets.prefabs, inner).unwrap_or_default();
                        let parts: Vec<_> = own.parts.iter().filter_map(inside).collect();
                        let missing = |part: &&String| {
                            was_gone(part) || own.gone.iter().any(|g| part_name(&name, g) == Some(part.as_str()))
                        };
                        Unit::Link(Instance {
                            root,
                            path: inner.clone(),
                            gone: all.iter().filter(missing).cloned().collect(),
                            parts,
                        })
                    }
                };
                done.insert(root);
                if let Unit::Link(instance) = &unit {
                    done.extend(instance.parts.iter().map(|p| p.1));
                }
                units.push((id, unit));
            }
        }
        for m in members {
            if let Some(instance) = instances.get(m) {
                done.extend(instance.parts.iter().map(|p| p.1).filter(|_| *m != e || own.is_none()));
            }
        }
        for m in in_child_order(world, members) {
            if m == e && own.is_some() || !done.insert(m) {
                continue;
            }
            let unit = match instances.get(&m) {
                Some(i) => Unit::Link(Instance {
                    root: i.root,
                    path: i.path.clone(),
                    parts: i.parts.clone(),
                    gone: i.gone.clone(),
                }),
                None => Unit::Own(m),
            };
            units.push((Entity::from_bits(next), unit));
            next += 1;
        }
        (units, next)
    }

    /// Prefab file `path` changed (`old` is what it was; the new one is
    /// read): brings its instances, and those of prefabs that include it, to
    /// what it says now. What the game or a level changed on one stays.
    /// `skip` is as it should be already.
    pub(super) fn update_instances(
        &mut self,
        path: &str,
        old: Rc<PrefabFile>,
        skip: Option<Entity>,
    ) -> Result<(), Error> {
        let mut before = self.assets.prefabs.clone();
        before.insert(path.to_string(), old);
        let mut scratch = Scratch::new(&self.world);
        // One that doesn't spawn is found before anything changes.
        let bare = |path: &str| PrefabEntry {
            id: Some(Entity::from_bits(0)),
            prefab: Some(path.to_string()),
            ..PrefabEntry::default()
        };
        Fresh::spawn(&mut scratch, &self.assets.prefabs, bare(path))?;
        let mut instances: Vec<Instance> = self.instances().into_values().collect();
        instances.sort_unstable_by_key(|i| i.root);
        instances.retain(|i| {
            let now = &self.assets.prefabs;
            Some(i.root) != skip && (prefab::uses(&before, &i.path, path) || prefab::uses(now, &i.path, path))
        });
        let mut plans = Vec::with_capacity(instances.len());
        let mut bares: HashMap<String, Fresh> = HashMap::new();
        for instance in instances {
            let members = instance.members("0");
            let names = named(&members);
            let id = Entity::from_bits(0);
            let world = &self.world;
            let poses = Poses::of(world);
            let place = Place::World;
            let mut entry = link_entry(world, &mut scratch, &before, &instance, id, &names, &poses, place, None)?;
            if !bares.contains_key(&instance.path) {
                let bare = Fresh::spawn(&mut scratch, &self.assets.prefabs, bare(&instance.path))?;
                bares.insert(instance.path.clone(), bare);
            }
            keep_whole(world, &names, &scratch.world, &bares[&instance.path], &mut entry)?;
            let after = scratch.spawn(&self.assets.prefabs, |spawner, world| {
                let members = spawner.entries(world, std::slice::from_ref(&entry))?.remove(0);
                Ok::<_, Error>(Fresh::of(members, &spawner.relative))
            })?;
            let record = instance_record(&instance.path, &self.assets.prefabs, &entry, &after.members)?;
            plans.push((instance, members, after, record));
        }
        let mut gone = Vec::new();
        for (_, members, after, _) in &plans {
            let goes = with_above(members, |name| after.names.get(name).is_none());
            for &(part, _) in &goes {
                self.world.despawn(part);
            }
            gone.extend(goes);
        }
        if !gone.is_empty() {
            for world in [&mut self.world, &mut scratch.world] {
                let all: Vec<Entity> = world.query::<Entity>().include_disabled().iter().collect();
                point_above(world, all, &gone)?;
            }
        }
        for (instance, members, after, record) in plans {
            self.bring_to(&scratch.world, &instance, members, &after, record)?;
        }
        crate::hierarchy::settle(&mut self.world);
        Ok(())
    }

    /// Makes `instance`, whose entities are `members`, what `after` is.
    fn bring_to(
        &mut self,
        scratch: &World,
        instance: &Instance,
        members: Members,
        after: &Fresh,
        record: PrefabInstance,
    ) -> Result<(), Error> {
        let mut live: HashMap<&str, Entity> = members.iter().map(|(n, e)| (n.as_str(), *e)).collect();
        let mut new = Vec::new();
        for (name, _) in &after.members {
            live.entry(name.as_str()).or_insert_with(|| {
                let e = self.world.spawn((Spawning,));
                new.push(e);
                e
            });
        }
        let now: Members = after
            .members
            .iter()
            .map(|(n, _)| (n.clone(), live[n.as_str()]))
            .collect();
        let names = named(&now);
        let still = Poses::default();
        let poses = Poses::of(&self.world);
        let mut places = HashMap::with_capacity(now.len());
        for ((name, from), &(_, e)) in after.members.iter().zip(&now) {
            let mut to = content(scratch, *from, &after.names, &still, Place::World)?;
            let root = after.roots.get(name).map(|root| live[root.as_str()]);
            let have = content(&self.world, e, &names, &poses, root.map_or(Place::World, Place::PartOf))?;
            for gone in have.keys().filter(|name| !to.contains_key(*name)) {
                self.world.remove_json(e, gone)?;
            }
            let mut at = Components::new();
            for name in ["Transform2D", "Transform3D"] {
                at.extend(to.remove_entry(name));
            }
            let (from, new) = (*from, new.contains(&e));
            places.insert(e, Goes { from, root, at, new });
            for (component, value) in to {
                if have
                    .get(&component)
                    .is_some_and(|have| same_component(&component, have, &value))
                {
                    continue;
                }
                Entity::with_names(&names, || reflect::put_json(&mut self.world, e, &component, value))?;
            }
            self.world.remove::<Spawning>(e);
            // Included prefabs list their parts too.
            let parts = scratch.get::<PrefabParts>(from).map(|parts| {
                let part = |p: &Entity| after.names.name(*p).and_then(|n| live.get(n).copied());
                PrefabParts(parts.0.iter().filter_map(part).collect())
            });
            match parts {
                Some(parts) if self.world.get::<PrefabParts>(e) != Some(&parts) => drop(self.world.insert(e, parts)),
                None => drop(self.world.remove::<PrefabParts>(e)),
                Some(_) => {}
            }
        }
        // All components are there: what each hangs off is known.
        let mut going = Going { scratch, places, poses };
        for &(_, e) in &now {
            going.put(&mut self.world, e)?;
        }
        self.world.insert(instance.root, record);
        crate::hierarchy::list_in_order(&mut self.world, new.iter().copied());
        #[cfg(feature = "3d")]
        crate::three::give_terrain_tiles(self, &new)?;
        // An instance of a level brings the level its new parts.
        if let Some(&level) = self.world.get::<crate::level_memory::BelongsToLevel>(instance.root) {
            let open = self.open_levels.iter().find(|open| open.root() == Some(level.0));
            if open.is_some_and(|open| !open.is_whole()) {
                for &e in &new {
                    self.world.insert(e, level);
                }
            }
            self.prefab_parts_changed(level.0, instance.root);
        }
        Ok(())
    }

    /// Reads prefab file `path` again, because it changed, and brings its
    /// instances up to date. On an error everything stays as it was.
    pub(crate) fn reload_prefab(&mut self, path: &str) -> Result<(), String> {
        // Effects are played from what they are now, also one that was broken.
        self.effects.files.clear();
        let Some(old) = self.assets.prefabs.get(path).cloned() else {
            return Ok(());
        };
        if self.session_active() {
            return Err("a lockstep session is running, and this would change only this peer".into());
        }
        let read = self.read_prefab(path).and_then(|file| {
            for inner in file.includes() {
                self.read_prefab_files(inner)?;
            }
            Ok(file)
        });
        let file = read.map_err(String::from)?;
        if file == old {
            return Ok(());
        }
        self.assets.prefabs.insert(path.to_string(), file);
        self.update_instances(path, old.clone(), None).map_err(|e| {
            self.assets.prefabs.insert(path.to_string(), old);
            String::from(e)
        })
    }
}

/// `entry` says what an instance changed of its prefab's components. Of one
/// that `prefab`, as it is now, doesn't have any more, it says all there is:
/// a few fields alone are no component. `names` are those of the instance.
fn keep_whole(
    world: &World,
    names: &Rc<EntityNames>,
    scratch: &World,
    prefab: &Fresh,
    entry: &mut PrefabEntry,
) -> Result<(), Error> {
    let link = entry.name();
    let parts = entry.parts.iter_mut().filter(|part| !part.gone);
    let parts = parts.map(|part| (format!("{link}/{}", part.part), &mut part.components));
    for (name, changed) in std::iter::once((link.clone(), &mut entry.components)).chain(parts) {
        let (Some(from), Some(e)) = (prefab.names.get(&name), names.get(&name)) else {
            continue;
        };
        for (component, value) in changed {
            // Transforms are whole without some of their fields.
            if !component.starts_with("Transform") && scratch.get_json(from, component).is_err() {
                *value = Entity::with_names(names, || world.get_json(e, component))?;
            }
        }
    }
    Ok(())
}

/// The entities of an instance (`members`, its root first) that are `gone`,
/// each with the nearest one above it that isn't.
pub(super) fn with_above(members: &Members, gone: impl Fn(&str) -> bool) -> Vec<(Entity, Entity)> {
    let live: HashMap<&str, Entity> = members.iter().map(|(name, e)| (name.as_str(), *e)).collect();
    let goes = members[1..].iter().filter(|(name, _)| gone(name));
    goes.map(|(name, e)| {
        let above = std::iter::successors(name.rsplit_once('/'), |(name, _)| name.rsplit_once('/'));
        let mut above = above.filter(|(name, _)| !gone(name));
        let above = above.find_map(|(name, _)| live.get(name).copied());
        (*e, above.unwrap_or(members[0].1))
    })
    .collect()
}

/// Where one of `entities` names a part that is gone, or hangs off it, it is
/// what is above that part from now on, as a file is read that names one.
/// `gone`: such parts, with what is above each ([`with_above`]).
pub(super) fn point_above(
    world: &mut World,
    entities: impl IntoIterator<Item = Entity>,
    gone: &[(Entity, Entity)],
) -> Result<(), Error> {
    if gone.is_empty() {
        return Ok(());
    }
    fn names_one(value: &Value, names: &EntityNames) -> bool {
        match value {
            Value::String(text) => names.get(text).is_some(),
            Value::Array(list) => list.iter().any(|value| names_one(value, names)),
            Value::Object(map) => map.values().any(|value| names_one(value, names)),
            _ => false,
        }
    }
    let (mut was, mut now) = (EntityNames::default(), EntityNames::default());
    for (i, (part, above)) in gone.iter().enumerate() {
        was.insert(format!("part that is gone/{i}"), *part);
        now.insert(format!("part that is gone/{i}"), *above);
    }
    let (was, now) = (Rc::new(was), Rc::new(now));
    for e in entities {
        let Value::Object(components) = Entity::with_names(&was, || world.entity_json(e))? else {
            continue;
        };
        for (name, value) in components {
            if !GIVEN.contains(&name.as_str()) && names_one(&value, &was) {
                Entity::with_names(&now, || reflect::put_json(world, e, &name, value))?;
            }
        }
    }
    Ok(())
}

/// Where an entity of an instance goes.
struct Goes {
    /// Who has its transforms, in the scratch world.
    from: Entity,
    /// What they are relative to: none for the instance's root.
    root: Option<Entity>,
    /// They, as a file has them.
    at: Components,
    /// Whether it is nowhere yet.
    new: bool,
}

/// The entities of an instance on their way to where its file puts them.
struct Going<'a> {
    scratch: &'a World,
    places: HashMap<Entity, Goes>,
    poses: Poses,
}

impl Going<'_> {
    /// Puts `e` where it goes, after what that depends on.
    fn put(&mut self, world: &mut World, e: Entity) -> Result<(), Error> {
        let Some(goes) = self.places.remove(&e) else {
            return Ok(());
        };
        for before in goes.root.into_iter().chain(super::attached_to(world, e)) {
            self.put(world, before)?;
        }
        let mut have = Components::new();
        match goes.root {
            Some(root) => relative(world, e, root, &self.poses, &mut have),
            None => {
                if let Some(t) = self.poses.of2d(world, e) {
                    have.insert("Transform2D".into(), reflect::to_json(&t).map_err(bad)?);
                }
                #[cfg(feature = "3d")]
                if let Some(t) = self.poses.of3d(world, e) {
                    have.insert("Transform3D".into(), reflect::to_json(&t).map_err(bad)?);
                }
            }
        }
        leave_out_placed(placed_by_parent(world, e), &mut have);
        let there = |(name, to): (&String, &Value)| have.get(name).is_some_and(|have| same_component(name, have, to));
        if goes.new || !goes.at.iter().all(there) {
            if let Some(&t) = self.scratch.get::<T2>(goes.from) {
                world.insert(e, t);
                self.poses.d2.remove(&e);
            }
            #[cfg(feature = "3d")]
            if let Some(&t) = self.scratch.get::<T3>(goes.from) {
                world.insert(e, t);
                self.poses.d3.remove(&e);
            }
            if let Some(root) = goes.root {
                super::compose(world, e, root);
            }
        }
        super::hang(world, e);
        Ok(())
    }
}

/// `members` (root first) with every parent's children after it, in the
/// parent's order; then the rest as they are.
fn in_child_order(world: &World, members: &[Entity]) -> Vec<Entity> {
    let all: HashSet<Entity> = members.iter().copied().collect();
    let mut out = Vec::with_capacity(members.len());
    let mut seen = HashSet::with_capacity(members.len());
    for &m in members {
        // Children come with the parent they hang off.
        if m != members[0] && world.parent(m).is_some_and(|p| all.contains(&p)) {
            continue;
        }
        let mut look = vec![m];
        while let Some(e) = look.pop() {
            if all.contains(&e) && seen.insert(e) {
                out.push(e);
                let children: Vec<Entity> = world.children(e).collect();
                look.extend(children.into_iter().rev());
            }
        }
    }
    // Attached since the last update: not listed yet.
    out.extend(members.iter().copied().filter(|e| !seen.contains(e)));
    out
}
