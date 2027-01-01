//! The world the views draw, made from a document: the engine in one of
//! the editor's textures. The stage follows the document, never the other
//! way round, and applies only what changed.

pub mod land;
pub mod maps;
mod rings;
mod rooms;
mod scatter;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_wgpu::wgpu;
use ponko::anim::Skeleton;
use ponko::assets::{AssetGroup, AssetSource, GroupId, GroupState};
use ponko::debug::DebugView;
use ponko::embed::{self, Embedded};
use ponko::gfx::Graphics;
use ponko::locale::Strings;
use ponko::prelude::*;
use ponko::visibility::Visibility;
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::document::{self, Document, Id};
use crate::ids::{ById, Ids};
use crate::json::nums;
use crate::live;
use crate::manifest;
use crate::mood::{LOOK, Mood};
use crate::options::{Options, Shading};
use crate::places::{self, Body, Outlines, Posed, Quad, Spot};
use crate::prefabs::{self, Part, Prefabs, link_to};
use crate::shapes::{Loops, Picture, Shape};
use crate::tools::gizmo::Ray;
use crate::transform;
use crate::view::{Camera, Kind};

/// The window's GPU device, shared by egui and every stage.
#[derive(Clone)]
pub struct Gpu {
    pub engine: embed::Gpu,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    /// Of the window.
    format: wgpu::TextureFormat,
    /// What draws the running game, once there was one.
    pictures: Arc<OnceLock<Arc<wgpu::RenderPipeline>>>,
}

impl Gpu {
    pub fn new(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self {
            engine: embed::Gpu::new(adapter, device.clone(), queue.clone()),
            queue,
            device,
            renderer,
            format,
            pictures: Arc::default(),
        }
    }

    /// The device as the engine has it.
    pub fn engine(&self) -> &embed::Gpu {
        &self.engine
    }

    pub fn pictures(&self) -> Arc<wgpu::RenderPipeline> {
        let make = || Arc::new(crate::game_view::pipeline(&self.device, self.format));
        self.pictures.get_or_init(make).clone()
    }
}

/// A project's assets folder, read by the engine's loading threads.
pub struct Folder(pub PathBuf);

impl AssetSource for Folder {
    fn id(&self) -> &str {
        "project"
    }

    fn contains(&self, name: &str) -> bool {
        self.path(name)
            .is_ok_and(|path| path.is_file() || live::has(&path) || crate::maps::read(&path).is_some())
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.path(name).ok()?.metadata().ok().map(|m| m.len())
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
        let bytes = self.path(name).and_then(|path| live::read(&path));
        bytes.map_err(|e| ponko::error::Error::from(e).with_path(name))
    }
}

impl Folder {
    /// Names stay inside the folder, whatever a level file says.
    fn path(&self, name: &str) -> std::io::Result<PathBuf> {
        let rel = Path::new(name);
        let inside = rel
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir));
        if inside && !name.contains(':') {
            Ok(self.0.join(rel))
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }
}

/// The components of the engine itself, physics included.
pub fn components() -> Value {
    let game = Game::new("Components", 1, 1).physics(Vec2::ZERO).physics3d(Vec3::ZERO);
    let mut world = game.run_headless(0);
    let mut list = ponko::reflect::component_list(&world);
    for item in list["components"].as_array_mut().into_iter().flatten() {
        if item["default"].is_null()
            && let Some(name) = item["name"].as_str()
        {
            item["default"] = defaults(&mut world, name, &item["schema"]).unwrap_or_default();
        }
    }
    list
}

/// What the fields of component `name` are when they are left out, for one
/// that has no default as a whole because some can't be: a collider has a
/// friction, but no shape until it is given one.
fn defaults(world: &mut World, name: &str, schema: &Value) -> Option<Value> {
    let mut least = crate::schema::blank(schema);
    let entity = world.spawn((OnStage,));
    world.set_json(entity, name, least.clone()).ok()?;
    let fields: Vec<String> = least.as_object()?.keys().cloned().collect();
    for field in fields {
        let value = least.as_object_mut()?.remove(&field)?;
        // What is there already would lend its fields.
        let _ = world.remove_json(entity, name);
        if world.set_json(entity, name, least.clone()).is_err() {
            least.as_object_mut()?.insert(field, value);
        }
    }
    let _ = world.remove_json(entity, name);
    world.set_json(entity, name, least.clone()).ok()?;
    let mut whole: Value = world.get_json(entity, name).ok()?;
    whole.as_object_mut()?.retain(|field, _| least.get(field).is_none());
    Some(whole)
}

/// Marks the stage's entities, so one without components can be there.
#[derive(Component)]
struct OnStage;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum AssetKind {
    Texture,
    Mesh,
}

enum Loading {
    Running(GroupId),
    Done,
}

/// Components that name an asset, with the field.
const ASSET_FIELDS: [(&str, &str, AssetKind); 8] = [
    ("Sprite", "texture", AssetKind::Texture),
    ("ParticleEmitter2D", "texture", AssetKind::Texture),
    ("ParticleEmitter3D", "texture", AssetKind::Texture),
    ("ParticleEmitter3D", "mesh", AssetKind::Mesh),
    ("Animation", "texture", AssetKind::Texture),
    ("ModelMaterial", "texture", AssetKind::Texture),
    ("Model", "mesh", AssetKind::Mesh),
    ("ShadowMesh", "mesh", AssetKind::Mesh),
];

/// Components that put their own picture into the sprite beside them.
const PLAY: [&str; 2] = ["Animation", "SpriteAnimator"];

/// Components that change nothing in the drawn world.
const NOT_DRAWN: [&str; 8] = [
    "Children",
    "PrefabInstance",
    "PrefabParts",
    "EntityName",
    // They would play.
    "AudioSource2D",
    "AudioSource3D",
    // A picture that goes along with the view is never where a click, its
    // outline and its handles are.
    "Parallax",
    // It would be before the free camera; the stage has it before the eyes of
    // who holds it.
    "HeldItem",
];

type Read = (String, Option<Picture>);

/// What the last picture was drawn from, besides the world.
#[derive(PartialEq)]
struct Drawn {
    camera: Camera,
    size: [u32; 2],
    scale: f32,
    look: Look,
    around: Vec<(Id, Color)>,
}

/// What is drawn, faintly, around a prefab that is edited where it stands:
/// the level it is in, as seen from it.
#[derive(Clone)]
pub struct Around {
    /// The level, and what that itself is in, each under a name that no file
    /// can have. The first has the others in it.
    pub files: Vec<(String, prefabs::Made)>,
    /// Where the origin of the first is.
    pub flat: d2::Transform,
    pub solid: d3::Transform,
    /// The light there.
    pub look: Option<Value>,
}

/// What the engine spawns by itself, such as the layers of a map, gets the
/// highest free id below this one: far from those the next entities of the
/// document get. Past the engine's own range for derived entities.
const SPAWNED: u32 = 200_000;

/// The id the instances are kept under that are [`Around`]: no entity's.
const AROUND: Id = Id::MAX;

/// What became of an entity.
#[derive(Clone, Copy, PartialEq)]
enum Became {
    /// It is where it was and shows what it did.
    Same,
    /// It shows what it did somewhere else.
    Moved,
    Other,
}

/// A link to a prefab, put together.
struct Instance {
    /// The link as it was then.
    of: Arc<document::Entity>,
    parts: Vec<Part>,
    /// The entity of the world of each part but the root, whose is the
    /// link's own.
    ids: Vec<Id>,
}

pub struct Stage {
    game: Embedded,
    gpu: Gpu,
    /// What the engine knows how to hold.
    reflected: HashSet<String>,
    /// Each entity as last applied.
    applied: ById<Arc<document::Entity>>,
    loading: BTreeMap<(AssetKind, String), Loading>,
    /// Entities with a component whose asset is still loading.
    waiting: Ids,
    /// What couldn't be shown: per entity and component, why.
    problems: BTreeMap<(Id, String), String>,
    /// The project's assets folder.
    assets: Option<PathBuf>,
    shapes: HashMap<String, Option<Arc<Shape>>>,
    lands: land::Lands,
    scatters: scatter::Scatters,
    /// Which pixels of the images can be seen, once a thread read them.
    pictures: HashMap<String, Option<Arc<Picture>>>,
    send: Sender<Read>,
    read: Receiver<Read>,
    reading: usize,
    outlines: Outlines,
    prefabs: Prefabs,
    instances: ById<Instance>,
    /// The link each entity is a part of that isn't in the level itself.
    owners: ById<Id>,
    /// Where to look for a free id for the next part.
    next_part: u32,
    /// Where every entity is.
    spots: ById<Spot>,
    /// Entities whose image or model is missing, with its name.
    missing: BTreeMap<Id, String>,
    texture: Option<egui::TextureId>,
    drawn: Option<Drawn>,
    /// Frames still to draw although nothing changes.
    frames: u32,
    /// Seconds that pass with the next frame drawn; in a level, none.
    passing: f32,
    /// What is written over everything.
    words: Vec<Words>,
    /// The fonts it is written in, by their files.
    fonts: HashMap<String, Result<Font, String>>,
    /// Which texts it was given: their version and the language.
    pub speaks: Option<(u64, String)>,
    /// The triangles and names of the parts of models, once asked for.
    parts: HashMap<String, Vec<(std::ops::Range<u32>, String)>>,
    /// The sound that plays, and its file.
    heard: Option<(String, Sound, Playing)>,
    /// The sounds of an animation that plays.
    cues: Vec<Cue>,
    around: Option<Around>,
    mood: Mood,
    maps: maps::Maps,
    /// The block map that isn't shown over a level.
    cut: Option<(Id, i32)>,
    /// The rooms that are seen into.
    open: rooms::Open,
    rings: rings::Rings,
}

impl Stage {
    /// An empty stage with the assets of the project whose folder is given.
    pub fn new(gpu: &Gpu, assets: Option<&Path>) -> Result<Self, String> {
        // Pixel art is as sharp as in the game.
        let filter = match assets.and_then(Path::parent) {
            Some(root) if manifest::sharp_pixels(root) => TextureFilter::Nearest,
            _ => TextureFilter::Linear,
        };
        let mut game = Game::new("Level", 64, 64)
            .hot_reload(false)
            .debug_draw(true)
            .default_texture_filter(filter)
            .embed(&gpu.engine, 64, 64)
            .map_err(|e| e.to_string())?;
        let ctx = game.ctx();
        if let Some(assets) = assets {
            ctx.assets.add_background_source(Folder(assets.to_path_buf()));
        }
        ctx.assets.set_group_frame_budget(6.0);
        // A loop without an end in somebody's shader would take the editor
        // along with the graphics card.
        ctx.gfx.guard_shaders(true);
        let far = Entity::from_bits(Id::from(SPAWNED));
        if ctx.world.spawn_at(far, (OnStage,)) {
            ctx.world.despawn(far);
        }
        let reflected = ctx.world.reflected_components();
        let reflected = reflected.into_iter().map(str::to_string).collect();
        let (send, read) = channel();
        Ok(Self {
            game,
            gpu: gpu.clone(),
            reflected,
            applied: ById::default(),
            loading: BTreeMap::new(),
            waiting: Ids::default(),
            problems: BTreeMap::new(),
            assets: assets.map(Path::to_path_buf),
            shapes: HashMap::new(),
            lands: land::Lands::default(),
            scatters: scatter::Scatters::default(),
            pictures: HashMap::new(),
            send,
            read,
            reading: 0,
            outlines: Outlines::default(),
            prefabs: Prefabs::default(),
            instances: ById::default(),
            owners: ById::default(),
            next_part: 0,
            spots: ById::default(),
            missing: BTreeMap::new(),
            texture: None,
            drawn: None,
            frames: 0,
            passing: 0.0,
            words: Vec::new(),
            fonts: HashMap::new(),
            speaks: None,
            parts: HashMap::new(),
            heard: None,
            cues: Vec::new(),
            around: None,
            mood: Mood::default(),
            maps: maps::Maps::default(),
            cut: None,
            open: rooms::Open::default(),
            rings: rings::Rings::default(),
        })
    }

    /// Draws `around`, or nothing, around what the document has.
    pub fn surround(&mut self, around: Option<Around>) {
        for (name, _) in self.around.iter().flat_map(|a| &a.files) {
            self.prefabs.put(name, None);
        }
        self.around = around;
        for (name, made) in self.around.iter().flat_map(|a| &a.files) {
            self.prefabs.put(name, Some(made));
        }
        self.surround_again();
    }

    /// Makes what is around anew: something in it changed or was loaded.
    fn surround_again(&mut self) {
        self.take_apart(AROUND);
        self.frames = self.frames.max(2);
        let Some(around) = &self.around else { return };
        let (flat, solid) = (around.flat, around.solid);
        let Some((name, _)) = around.files.first() else { return };
        let (link, assets) = (link_to(name), self.assets.clone().map(Folder));
        let read = |name: &str| read_file(assets.as_ref(), name);
        let Ok(mut parts) = self.prefabs.assemble(&link, &read) else {
            return;
        };
        for part in &mut parts {
            fade(&mut part.components);
        }
        let ids = parts[1..].iter().filter_map(|_| self.new_part(AROUND)).collect();
        let of = Arc::new(link);
        self.instances.insert(AROUND, Instance { of, parts, ids });
        self.place_parts(AROUND, Some(flat), Some(solid));
    }

    /// Why component `name` of `id` isn't shown, if something is wrong.
    pub fn problem(&self, id: Id, name: &str) -> Option<&str> {
        let why = self.problems.get(&(id, name.to_string()))?;
        Some(crate::log::ours(why))
    }

    /// Component `name` of `id` as the engine holds it, with every field.
    pub fn value(&mut self, id: Id, name: &str) -> Option<Value> {
        let world = &mut self.game.ctx().world;
        world.get_json(Entity::from_bits(id), name).ok()?.into()
    }

    pub fn problems(&self) -> impl Iterator<Item = (Id, &str, &str)> {
        self.problems
            .iter()
            .filter(|((id, _), _)| self.owners.get(id) != Some(&AROUND))
            .map(|((id, component), why)| (*id, component.as_str(), crate::log::ours(why)))
    }

    /// Everything that is there, by entity: its components, where it is and
    /// what is wrong with it. To compare two stages.
    #[cfg(test)]
    pub fn contents(&mut self, doc: &Document) -> BTreeMap<String, Value> {
        let mut names: ById<String> = doc.ids().iter().map(|id| (*id, id.to_string())).collect();
        for (link, instance) in &self.instances {
            let parts = instance.ids.iter().enumerate();
            names.extend(parts.map(|(i, id)| (*id, format!("{link} part {}", i + 1))));
        }
        let mut out = BTreeMap::new();
        let world = &mut self.game.ctx().world;
        let all: Vec<Entity> = world.query::<(Entity, &OnStage)>().iter().map(|(e, _)| e).collect();
        for entity in all {
            let id = entity.to_bits();
            let name = names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("{id}, which is gone"));
            // The list of who hangs off it stays, empty, a probe counts how
            // often it was taken, and colliders bring a body of their own.
            const OWN: [&str; 8] = [
                "Children",
                "ReflectionProbe3D",
                "Transform2D",
                "Transform3D",
                "RigidBody",
                "RigidBody3D",
                "Velocity",
                "Velocity3D",
            ];
            for component in self.reflected.iter().filter(|c| !OWN.contains(&c.as_str())) {
                if let Ok(value) = world.get_json(entity, component) {
                    out.insert(format!("{name}: {component}"), value);
                }
            }
        }
        for (id, name) in &names {
            let Some(spot) = self.spots.get(id) else { continue };
            // Where it is drawn, and where a click finds it, if the document
            // says where: some components bring a place of their own, also
            // to what it hangs off.
            let entity = Entity::from_bits(*id);
            let up = |id: &Id| doc.entity(*id).and_then(|e| e.parent());
            let line: Vec<Id> = std::iter::successors(Some(*id), up).take(99).collect();
            let says = |place: &str| {
                let of = |id| {
                    self.applied
                        .get(id)
                        .is_some_and(|e: &Arc<document::Entity>| e.has(place))
                };
                line.iter().all(of)
            };
            let flat = world.get::<d2::Transform>(entity).filter(|_| says("Transform2D"));
            let solid = world.get::<d3::Transform>(entity).filter(|_| says("Transform3D"));
            let drawn = json!({
                "flat": flat.map(transform::write_2d),
                "solid": solid.map(transform::write_3d),
            });
            out.insert(format!("{name} is drawn"), drawn);
            let there = json!({
                "flat": spot.flat.as_ref().map(transform::write_2d),
                "solid": spot.solid.as_ref().map(transform::write_3d),
                "quad": spot.quad.as_ref().map(|q| (q.corners.map(|c| c.to_array()), q.z, &q.image)),
                "body": spot.body.as_ref().map(|b| transform::write_3d(&b.at)),
            });
            out.insert(format!("{name} is at"), there);
        }
        for ((id, component), why) in &self.problems {
            let name = names.get(id).cloned().unwrap_or_else(|| format!("{id}, which is gone"));
            out.insert(format!("{name}, problem with {component}"), json!(why));
        }
        for (id, file) in &self.missing {
            let name = names.get(id).cloned().unwrap_or_else(|| format!("{id}, which is gone"));
            out.insert(format!("{name} misses"), json!(file));
        }
        out
    }

    /// How many assets are loaded and asked for, while some are missing.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let done = self.loading.values().filter(|l| matches!(l, Loading::Done)).count();
        (done < self.loading.len()).then_some((done, self.loading.len()))
    }

    /// Brings the world up to date with `doc`, leaving out `hidden`.
    pub fn sync(&mut self, doc: &mut Document, hidden: &Ids) {
        self.take_pictures();
        self.follow_maps();
        self.follow_lands();
        self.follow_scatters();
        let look = self.around.as_ref().and_then(|around| around.look.as_ref());
        if self.mood.want(doc.resources().get(LOOK).or(look)) {
            self.frames = self.frames.max(2);
        }
        let changed = doc.take_changes();
        let settled = self.pump_assets();
        if changed.is_empty() && (self.waiting.is_empty() || !settled) {
            return;
        }
        let mut ids: Vec<Id> = changed.into_iter().collect();
        if settled {
            let owners = &self.owners;
            ids.extend(self.waiting.drain().map(|id| owners.get(&id).copied().unwrap_or(id)));
        }
        // An entity came whose id a part has: the part gets another.
        let taken: Vec<Id> = ids.iter().filter_map(|id| self.owners.get(id).copied()).collect();
        for &link in &taken {
            self.take_apart(link);
        }
        ids.extend(taken);
        ids.sort_unstable();
        ids.dedup();
        // Not one of the document's.
        if ids.pop_if(|last| *last == AROUND).is_some() {
            self.surround_again();
        }
        self.frames = self.frames.max(2);
        self.open.stale = true;
        // All of them first: they may refer to each other.
        let ctx = self.game.ctx();
        for &id in &ids {
            let entity = Entity::from_bits(id);
            if doc.entity(id).is_none() || ctx.world.has::<OnStage>(entity) {
                continue;
            }
            // The engine may have despawned it: all of it is new now.
            self.applied.remove(&id);
            if !ctx.world.spawn_at(entity, (OnStage,)) {
                let why = "the engine can't give it its id".to_string();
                self.problems.insert((id, "EntityName".into()), why);
            }
        }
        // Those that may show something else than before.
        let mut other = Ids::default();
        ids.retain(|&id| {
            let entity = doc.entity(id).cloned();
            if let Some(path) = entity.as_ref().and_then(|e| e.prefab()) {
                // Hidden or not: what hangs off it stands where it says.
                self.read_given(doc, path);
            }
            match entity.filter(|_| !hidden.contains(&id)) {
                Some(link) if link.prefab().is_some() => {
                    self.put_together(doc, id, &link);
                    other.insert(id);
                }
                entity => {
                    self.take_apart(id);
                    let became = self.apply(id, entity.as_ref());
                    match self.spots.get(&id) {
                        Some(spot) if became == Became::Same => {
                            let (flat, solid) = (spot.flat, spot.solid);
                            self.stand(id, flat, solid);
                            return false;
                        }
                        Some(_) if became == Became::Moved => {}
                        _ => drop(other.insert(id)),
                    }
                }
            }
            true
        });
        self.game.ctx().world.update_hierarchy();
        // What hangs off them moved along.
        let tree = doc.tree();
        let mut seen: Ids = ids.iter().copied().collect();
        let mut at = 0;
        while at < ids.len() {
            let children = tree.children(ids[at]).iter().copied();
            ids.extend(children.filter(|&child| seen.insert(child)));
            at += 1;
        }
        for id in ids {
            if doc.entity(id).is_none() {
                self.spots.remove(&id);
                continue;
            }
            let spot = Spot::new(doc, id);
            let (flat, solid) = (spot.flat, spot.solid);
            self.stand(id, flat, solid);
            if other.contains(&id) || !self.shift(id, &spot) {
                self.place(id, spot);
            }
            self.place_parts(id, flat, solid);
        }
    }

    /// Has `doc` know what prefab `path` gives its root.
    fn read_given(&mut self, doc: &mut Document, path: &str) {
        if doc.is_given(path) {
            return;
        }
        let assets = self.assets.clone().map(Folder);
        let read = |name: &str| read_file(assets.as_ref(), name);
        doc.give(path, self.prefabs.given(path, &read).ok());
    }

    /// Makes link `id` and its parts what the prefab and the link say.
    fn put_together(&mut self, doc: &mut Document, id: Id, link: &Arc<document::Entity>) {
        let Some(path) = link.prefab() else { return };
        // Being moved, it needs none of this again.
        let same = self.instances.get(&id).is_some_and(|i| moved_only(&i.of, link));
        if !same {
            let assets = self.assets.clone().map(Folder);
            let read = |name: &str| read_file(assets.as_ref(), name);
            let made = self.prefabs.assemble(link, &read);
            self.take_apart(id);
            match made {
                Ok(parts) => {
                    let ids = parts[1..].iter().filter_map(|_| self.new_part(id)).collect();
                    let of = link.clone();
                    self.instances.insert(id, Instance { of, parts, ids });
                }
                Err(why) => {
                    self.apply(id, Some(&Arc::new(stand_in_for(link))));
                    self.problems.insert((id, "prefab".into()), why);
                    self.missing.insert(id, path.to_string());
                    return;
                }
            }
        }
        let Some(instance) = self.instances.get_mut(&id) else {
            return;
        };
        instance.of = link.clone();
        let mut root = document::Entity::new(json!({}));
        root.components.clone_from(&instance.parts[0].components);
        // Where it is, the link says, which may have moved since.
        let given = doc.given(id);
        for name in PLACES {
            let given = given.filter(|_| !link.is_removed(name));
            let value = match (given.and_then(|given| given.get(name)), link.get(name)) {
                (Some(given), Some(own)) => prefabs::with_changes(given, own),
                (Some(value), None) | (None, Some(value)) => value.clone(),
                (None, None) => {
                    root.components.remove(name);
                    continue;
                }
            };
            root.components.insert(name.into(), value);
        }
        self.apply(id, Some(&Arc::new(root)));
    }

    /// A link to prefab `name` at a place, if its root can be there.
    pub fn link_for(&mut self, name: &str, at: Place) -> Option<document::Entity> {
        let assets = self.assets.clone().map(Folder);
        let mut link = link_to(name);
        let parts = self
            .prefabs
            .assemble(&link, &|name| read_file(assets.as_ref(), name))
            .ok()?;
        let (place, position) = match at {
            Place::Flat(at) => ("Transform2D", nums(&at.to_array())),
            Place::Solid(at) => ("Transform3D", nums(&at.to_array())),
        };
        parts[0].components.contains_key(place).then(|| {
            link.components.insert(place.into(), json!({ "position": position }));
            link
        })
    }

    /// Takes the parts of link `id` out of the world.
    fn take_apart(&mut self, id: Id) {
        let Some(instance) = self.instances.remove(&id) else {
            return;
        };
        for part in instance.ids {
            self.apply(part, None);
            self.game.ctx().world.despawn(Entity::from_bits(part));
            self.owners.remove(&part);
            self.spots.remove(&part);
            self.waiting.remove(&part);
        }
    }

    /// An entity for a part of link `of`, far from the ids of the level.
    fn new_part(&mut self, of: Id) -> Option<Id> {
        const FAR: u32 = 100_000;
        let world = &mut self.game.ctx().world;
        for _ in 0..1000 {
            let after = if of == AROUND { 0 } else { of as u32 };
            self.next_part = self.next_part.max(after.saturating_add(FAR)) + 1;
            let id = Id::from(self.next_part);
            if world.spawn_at(Entity::from_bits(id), (OnStage,)) {
                self.owners.insert(id, of);
                return Some(id);
            }
        }
        None
    }

    /// Puts the parts of link `id`, which is at `flat` or `solid`, where
    /// they are on it.
    fn place_parts(&mut self, id: Id, flat: Option<d2::Transform>, solid: Option<d3::Transform>) {
        let Some(instance) = self.instances.remove(&id) else {
            return;
        };
        let mut at: Vec<Option<(Option<d2::Transform>, Option<d3::Transform>)>> = vec![None; instance.parts.len()];
        at[0] = Some((flat, solid));
        for i in 1..at.len() {
            pose(&instance.parts, &mut at, i, 0);
        }
        for ((part, &there), at) in instance.parts[1..].iter().zip(&instance.ids).zip(&at[1..]) {
            let has = |name: &str| part.components.contains_key(name);
            let (flat, solid) = at.unwrap_or_default();
            let (flat, solid) = (
                flat.filter(|_| has("Transform2D")),
                solid.filter(|_| has("Transform3D")),
            );
            let mut entity = document::Entity::new(json!({}));
            let kept = part
                .components
                .iter()
                .filter(|(name, _)| !TIES.contains(&name.as_str()));
            entity.components = kept.map(|(name, value)| (name.clone(), value.clone())).collect();
            if let Some(flat) = &flat {
                entity
                    .components
                    .insert("Transform2D".into(), transform::write_2d(flat));
            }
            if let Some(solid) = &solid {
                entity
                    .components
                    .insert("Transform3D".into(), transform::write_3d(solid));
            }
            self.apply(there, Some(&Arc::new(entity)));
            let spot = Spot {
                flat,
                solid,
                ..Spot::default()
            };
            self.place(there, spot);
        }
        self.instances.insert(id, instance);
    }

    /// The parts of link `id`, as entities that only the stage has.
    pub fn parts(&self, id: Id) -> &[Id] {
        self.instances.get(&id).map_or(&[], |i| &i.ids)
    }

    /// The parts of link `id`, each by its name in the prefab, with where it
    /// is.
    pub fn named_parts(&self, id: Id) -> impl Iterator<Item = (&str, &Spot)> {
        let instance = self.instances.get(&id).into_iter();
        let all = instance.flat_map(|i| i.parts[1..].iter().zip(&i.ids));
        all.filter_map(|(part, id)| Some((part.name.as_str(), self.spots.get(id)?)))
    }

    /// Whether `entity`, whose id is `id`, or a part of it shows
    /// `component`, be it loaded or not.
    pub fn has_picture(&self, id: Id, entity: &document::Entity, component: &str) -> bool {
        let parts = self.instances.get(&id).map_or(&[][..], |i| &i.parts);
        entity.has(component)
            || self.missing.contains_key(&id)
            || parts.iter().any(|part| part.components.contains_key(component))
    }

    /// Everything that is seen of `ids`: what they and their parts show.
    pub fn shown(&self, ids: impl IntoIterator<Item = Id>) -> impl Iterator<Item = &Spot> {
        let all = ids
            .into_iter()
            .flat_map(|id| std::iter::once(id).chain(self.parts(id).iter().copied()));
        all.filter(|&id| !self.is_left_out(id))
            .filter_map(|id| self.spots.get(&id))
    }

    /// Where the game's camera is when a level starts whose camera follows
    /// an entity, and how it looks: behind that one, as the level's own
    /// third-person camera says or else the usual one.
    pub fn follows(&mut self) -> Option<Eye> {
        let ctx = self.game.ctx();
        let mut target = ctx.world.query::<&d3::Transform>().filter::<With<CameraTarget>>();
        let target = target.iter().next()?.position;
        let rig = ctx.world.get_resource::<d3::ThirdPersonCamera>();
        let mut rig = rig.copied().unwrap_or_default();
        rig.snap();
        let mut camera = d3::Camera::new(Vec2::ONE);
        rig.update(&mut camera, target, 0.0);
        Some(Eye::Solid {
            position: camera.position,
            turn: camera.rotation,
            view: camera.fov_y.to_degrees(),
        })
    }

    /// Reads material `name` again, for all that have it. One that is
    /// broken for a moment stays as it was.
    pub fn material_changed(&mut self, name: &str) {
        if let Err(why) = self.game.ctx().reload_material(name) {
            eprintln!("{name}: {why}");
        }
        self.frames = self.frames.max(2);
    }

    /// Reads shader `name` again, for all that have it. One that is broken
    /// for a moment stays as it was. False if something has to be drawn anew
    /// to have it.
    pub fn shader_changed(&mut self, name: &str) -> bool {
        self.frames = self.frames.max(2);
        match self.game.ctx().reload_shader(name) {
            Ok(there) => there || self.problems.is_empty(),
            Err(_) => true,
        }
    }

    /// File `name` of the project changed: looks at the prefabs that have
    /// it in them again.
    pub fn file_changed(&mut self, doc: &mut Document, name: &str) {
        if self.mood.file_changed() {
            self.frames = self.frames.max(2);
        }
        let uses = |file: &str| self.prefabs.uses(file, name);
        let mut ids = doc.ids().to_vec();
        // Ground that didn't load may now: its file, or one that names.
        self.shapes.retain(|_, shape| shape.is_some());
        ids.retain(|&id| {
            doc.entity(id).and_then(|e| e.prefab()).is_some_and(uses)
                || self.problem(id, "TerrainFile").is_some()
                || self.problem(id, "ScatterFile").is_some()
        });
        doc.forget_given_of(uses);
        let around = self.around.as_ref().and_then(|a| a.files.first());
        let around = around.is_some_and(|(around, _)| self.prefabs.uses(around, name));
        self.prefabs.forget(name);
        if around {
            self.surround_again();
        }
        for id in &ids {
            self.take_apart(*id);
        }
        doc.touch(&ids);
    }

    /// Has entity `id` drawn at `flat` or `solid`, where the document has
    /// it. The engine takes what is attached along with its parent, and
    /// leaves it there when it is taken off, or its parent has no place.
    fn stand(&mut self, id: Id, flat: Option<d2::Transform>, solid: Option<d3::Transform>) {
        let Some(applied) = self.applied.get(&id) else { return };
        let (entity, world) = (Entity::from_bits(id), &mut self.game.ctx().world);
        if let Some(at) = flat.filter(|_| applied.has("Transform2D"))
            && world.get::<d2::Transform>(entity).is_some_and(|t| *t != at)
        {
            world.insert(entity, at);
        }
        if let Some(at) = solid.filter(|_| applied.has("Transform3D"))
            && world.get::<d3::Transform>(entity).is_some_and(|t| *t != at)
        {
            world.insert(entity, at);
        }
    }

    /// Notes that `id`, which shows what it did, is at `spot` now. Whether
    /// that is all there is to it.
    fn shift(&mut self, id: Id, to: &Spot) -> bool {
        let (Some(entity), Some(spot)) = (self.applied.get(&id), self.spots.get_mut(&id)) else {
            return false;
        };
        if spot.flat.is_some() != to.flat.is_some() || spot.solid.is_some() != to.solid.is_some() {
            return false;
        }
        if let (Some(at), Some(quad)) = (&to.flat, &mut spot.quad) {
            quad.shift(at);
        }
        if let (Some(at), Some(body)) = (&to.solid, &mut spot.body) {
            let at = if entity.has("TerrainFile") {
                d3::Transform::at(at.position)
            } else {
                *at
            };
            *body = body.moved(at);
        }
        (spot.flat, spot.solid) = (to.flat, to.solid);
        true
    }

    /// Notes that `id` is at `spot` now, and what it shows there.
    fn place(&mut self, id: Id, mut spot: Spot) {
        let Some(entity) = self.applied.get(&id).cloned() else {
            // Hidden: it is there, but nothing of it is seen.
            self.spots.insert(id, spot);
            return;
        };
        if let Some(at) = &spot.flat
            && let Some((sprite, image)) = self.sprite(id, &entity)
        {
            let ctx = self.game.ctx();
            let lost = self.missing.contains_key(&id);
            let slice = ctx.world.get::<d2::SpriteSlice>(Entity::from_bits(id)).copied();
            let slice = slice.filter(|_| !lost);
            spot.backdrop = ctx.world.get::<d2::Backdrop>(Entity::from_bits(id)).copied();
            let covers = ctx.gfx.sprite_box(&sprite, slice.as_ref());
            let region = sprite.region.unwrap_or(Rect {
                min: Vec2::ZERO,
                max: sprite.texture.size(),
            });
            let mut quad = places::quad(at, covers, sprite.z, region, image);
            // The parts of a slice aren't where they are in the image: it
            // counts as a whole box.
            if slice.is_none() {
                quad.picture = self.picture(&quad.image);
            }
            spot.quad = Some(quad);
        }
        if let (Some(at), Some(file)) = (&spot.flat, entity.get("TileMapFile")) {
            spot.quad = self.map_quad(id, at, file);
        }
        if let Some(at) = spot.flat.filter(|_| entity.has("Text2D") && spot.quad.is_none())
            && let Some((size, z)) = self.sign(id)
        {
            let covers = Rect {
                min: -size / 2.0,
                max: size / 2.0,
            };
            let region = Rect {
                min: Vec2::ZERO,
                max: size,
            };
            spot.quad = Some(places::quad(&at, covers, z, region, String::new()));
        }
        if let Some(at) = spot.flat.filter(|_| entity.has("Skeleton2D") && spot.quad.is_none())
            && let Some(figure) = self
                .game
                .ctx()
                .world
                .get::<ponko::skeleton2d::Skeleton>(Entity::from_bits(id))
            && let Some(covers) = figure.bounds()
        {
            let region = Rect {
                min: Vec2::ZERO,
                max: covers.size(),
            };
            spot.quad = Some(places::quad(&at, covers, figure.z, region, String::new()));
        }
        if let (Some(at), Some(model)) = (&spot.solid, entity.get("Model")) {
            let shape = if self.missing.contains_key(&id) {
                self.shape("shape:cube")
            } else {
                model
                    .get("mesh")
                    .and_then(Value::as_str)
                    .and_then(|mesh| self.shape(mesh))
            };
            spot.body = shape.map(|shape| Body::new(*at, shape));
        }
        if let (Some(at), Some(file)) = (&spot.solid, entity.get("TerrainFile"))
            && let Some(shape) = file
                .get("path")
                .and_then(Value::as_str)
                .and_then(|p| self.ground(id, p))
        {
            // The engine only moves it.
            spot.body = Some(Body::new(d3::Transform::at(at.position), shape));
        }
        if let (Some(at), Some(value)) = (&spot.solid, entity.get(crate::blocks::NAME)) {
            spot.body = self.blocks(id, value).map(|shape| Body::new(*at, shape));
        }
        if let Some(at) = spot.solid.filter(|_| entity.has("Text3D")) {
            spot.body = self.plate(id).map(|shape| Body::new(at, Arc::new(shape)));
        }
        self.spots.insert(id, spot);
    }

    /// Shows a block map only up to a level, to see into it; all of it with
    /// `None`.
    pub fn cut_blocks(&mut self, cut: Option<(Id, i32)>) {
        let was = std::mem::replace(&mut self.cut, cut);
        if was == cut {
            return;
        }
        for (id, _) in was.into_iter().chain(cut) {
            let value = self.applied.get(&id).and_then(|e| e.get(crate::blocks::NAME)).cloned();
            let (Some(value), Some(at)) = (value, self.spots.get(&id).and_then(|spot| spot.solid)) else {
                continue;
            };
            if let Ok(map) = crate::blocks::read(&value) {
                self.game.ctx().world.insert(Entity::from_bits(id), map);
            }
            let shape = self.blocks(id, &value);
            if let Some(spot) = self.spots.get_mut(&id) {
                spot.body = shape.map(|shape| Body::new(at, shape));
            }
        }
        self.frames = self.frames.max(2);
    }

    /// The shape of block map `id`, which `value` says, as far as it is
    /// shown.
    fn blocks(&mut self, id: Id, value: &Value) -> Option<Arc<Shape>> {
        let entity = Entity::from_bits(id);
        if let Some((_, level)) = self.cut.filter(|(cut, _)| *cut == id)
            && let Ok(map) = crate::blocks::read(value)
        {
            let map = crate::blocks::plan::up_to(map, level);
            self.game.ctx().world.insert(entity, map);
        }
        let surface = self.game.ctx().block_map_surface(entity)?;
        Shape::new(&surface).map(Arc::new)
    }

    /// How large the letters of `id` are in a 2D world, and at which depth.
    fn sign(&mut self, id: Id) -> Option<(Vec2, f32)> {
        let text = self.game.ctx().world.get::<d2::Text>(Entity::from_bits(id))?;
        let (said, font, size, z) = (text.text.clone(), text.font, text.size, text.z);
        Some((self.letters(said, font, size), z))
    }

    /// How large `said`, or the text with that key, is in lines `high`.
    fn letters(&mut self, mut said: String, mut font: Font, high: f32) -> Vec2 {
        let ctx = self.game.ctx();
        if let Some(strings) = ctx.world.get_resource::<Strings>().filter(|s| s.contains(&said)) {
            said = strings.get(&said).into_owned();
            font = strings.font().unwrap_or(font);
        }
        const SHARP: f32 = 32.0;
        ctx.gfx.measure_text_ex(&said, font, SHARP) * (high / SHARP)
    }

    /// As much room as the letters of `id` take, to be clicked.
    fn plate(&mut self, id: Id) -> Option<Shape> {
        let ctx = self.game.ctx();
        let text = ctx.world.get::<d3::Text>(Entity::from_bits(id))?;
        let (said, font, high) = (text.text.clone(), text.font, text.size);
        let size = self.letters(said, font, high);
        let mut plate = ponko::render::MeshData::cube(1.0);
        for point in &mut plate.positions {
            *point *= size.extend(high * 0.05);
        }
        Shape::new(&plate)
    }

    /// The languages that signs are written in, and the file of the font
    /// they have in the current one.
    pub fn speak(&mut self, mut strings: Strings, font: Option<&str>) {
        if let Some(Ok(font)) = font.map(|name| self.font(Some(name))) {
            let language = strings.language().to_string();
            strings.set_font(&language, font);
        }
        self.game.ctx().world.insert_resource(strings);
        let signs = self
            .applied
            .iter()
            .filter(|(_, entity)| entity.has("Text2D") || entity.has("Text3D"));
        let signs: Vec<Id> = signs.map(|(id, _)| *id).collect();
        for id in signs {
            if let Some(spot) = self.spots.get(&id).cloned() {
                self.place(id, spot);
            }
        }
        self.frames = self.frames.max(2);
    }

    /// Hides backdrops, or has those of `selected` stand at their place, where
    /// they are moved.
    pub fn show_backdrops(&mut self, on: bool, selected: &[Id]) {
        let shown = self.spots.iter().filter(|(_, spot)| spot.backdrop.is_some());
        let mut in_place: Vec<Entity> = shown
            .filter(|(id, _)| selected.contains(id))
            .map(|(id, _)| Entity::from_bits(*id))
            .collect();
        in_place.sort_unstable();
        let how = ponko::gfx::BackdropView { hidden: !on, in_place };
        if self.game.ctx().gfx.show_backdrops(how) {
            self.frames = self.frames.max(1);
        }
    }

    /// Where `id` is, and what it shows there.
    pub fn spot(&self, id: Id) -> Option<&Spot> {
        self.spots.get(&id)
    }

    /// The image or model `id` should show, if that is missing.
    pub fn missing(&self) -> impl Iterator<Item = (Id, &str)> {
        let missing = self.missing.iter();
        let missing = missing.filter(|(id, _)| self.owners.get(id) != Some(&AROUND));
        missing.map(|(id, name)| (*id, name.as_str()))
    }

    /// The missing image or model of `id`.
    pub fn missing_of(&self, id: Id) -> Option<&str> {
        self.missing.get(&id).map(String::as_str)
    }

    /// Whether something about `id` doesn't work.
    pub fn trouble(&self, id: Id) -> bool {
        let first = (id, String::new());
        self.missing.contains_key(&id)
            || self
                .problems
                .range(first..)
                .next()
                .is_some_and(|((of, _), _)| *of == id)
    }

    /// How many problems there are.
    pub fn troubles(&self) -> usize {
        self.missing.len() + self.problems.len()
    }

    /// Which pixels of image `name` can be seen; reads it first, so `None`
    /// for a while.
    fn picture(&mut self, name: &str) -> Option<Arc<Picture>> {
        if let Some(known) = self.pictures.get(name) {
            return known.clone();
        }
        self.pictures.insert(name.to_string(), None);
        let file = self.assets.as_ref().map(|folder| Folder(folder.clone()));
        let (send, name) = (self.send.clone(), name.to_string());
        let look = move || {
            let image = crate::thumbnails::shape(&name).or_else(|| {
                let bytes = file.as_ref()?.read(&name).ok()?;
                Some(image::load_from_memory(&bytes).ok()?.into_rgba8())
            });
            let _ = send.send((name, image.as_ref().map(Picture::new)));
        };
        if std::thread::Builder::new().name("outline".into()).spawn(look).is_ok() {
            self.reading += 1;
        }
        None
    }

    fn take_pictures(&mut self) {
        while let Ok((name, picture)) = self.read.try_recv() {
            self.reading -= 1;
            let Some(picture) = picture.map(Arc::new) else {
                continue;
            };
            for quad in self.spots.values_mut().filter_map(|s| s.quad.as_mut()) {
                if quad.image == name {
                    quad.picture = Some(picture.clone());
                }
            }
            self.pictures.insert(name, Some(picture));
            self.frames = self.frames.max(1);
        }
    }

    /// Makes entity `id` of the world what `now` says. A removed or hidden
    /// one stays without components: its id must be free to come back.
    fn apply(&mut self, id: Id, now: Option<&Arc<document::Entity>>) -> Became {
        let entity = Entity::from_bits(id);
        if let Some(now) = now
            && self.problems.is_empty()
            && self.missing.is_empty()
            && let Some(before) = self.applied.get_mut(&id)
            && let Some(places) = new_places(before, now)
            && self.game.ctx().world.is_alive(entity)
        {
            let world = &mut self.game.ctx().world;
            let [flat, solid] = places;
            if let Some(value) = flat {
                world.insert(entity, transform::read_2d(value));
            }
            if let Some(value) = solid {
                world.insert(entity, transform::read_3d(value));
            }
            *before = now.clone();
            let moved = flat.is_some() || solid.is_some();
            return if moved { Became::Moved } else { Became::Same };
        }
        let before = self.applied.remove(&id);
        let (mut stays, mut moved) = (before.is_some() && now.is_some(), false);
        let before = before.unwrap_or_default();
        let is_place = |name: &String| PLACES.contains(&name.as_str());
        let shows = |name: &String| {
            [
                "Sprite",
                "SpriteSlice",
                "Backdrop",
                "SpriteAnimator",
                "Model",
                "TerrainFile",
                "ScatterFile",
                "TileMapFile",
                "Text2D",
                "Text3D",
                "Skeleton2D",
                crate::blocks::NAME,
            ]
            .contains(&name.as_str())
        };
        let seen = |name: &String| is_place(name) || shows(name);
        let empty = Arc::default();
        let after = now.unwrap_or(&empty);
        // What failed is tried again.
        let mut failed: Vec<String> = Vec::new();
        if !self.problems.is_empty() {
            self.problems.retain(|(of, name), _| {
                let other = *of != id;
                if !other {
                    failed.push(name.clone());
                }
                other
            });
        }
        stays &= self.missing.remove(&id).is_none();
        let ctx = self.game.ctx();
        if !ctx.world.is_alive(entity) {
            return Became::Other;
        }
        let mut lost = false;
        for name in before.components.keys() {
            stays &= after.has(name) || !seen(name);
            if !after.has(name) && self.reflected.contains(name) {
                lost |= ctx.world.remove_json(entity, name) == Ok(true);
            }
        }
        // What one of those needed and brought along goes with it: a car's
        // wheels and body. Whoever else needs it brings it again.
        let mut brought = false;
        if lost {
            let made = |name: &str| before.has(name) || after.has(name) || crate::schema::INTERNAL.contains(&name);
            for name in self.reflected.iter().filter(|name| !made(name)) {
                brought |= ctx.world.remove_json(entity, name) == Ok(true);
            }
        }
        if before.get("TileMapFile") != after.get("TileMapFile") || failed.iter().any(|name| name == "TileMapFile") {
            self.map_applied(id, after.get("TileMapFile"));
        }
        let ctx = self.game.ctx();
        // One that played left its last picture, in a sprite of its own if
        // there was none.
        let played = PLAY
            .iter()
            .any(|name| before.has(name) && before.get(name) != after.get(name));
        if played && !after.has("Sprite") {
            let _ = ctx.world.remove_json(entity, "Sprite");
        }
        let mut held_back = Vec::new();
        for (name, value) in &after.components {
            let again = failed.contains(name) || (played && name == "Sprite");
            let same = before.get(name) == Some(value) && !again && !brought;
            if same {
                continue;
            }
            if is_place(name) && before.has(name) {
                moved = true;
            } else {
                stays &= !seen(name);
            }
            if !self.reflected.contains(name) || NOT_DRAWN.contains(&name.as_str()) {
                continue;
            }
            // One that names no file yet: loading nothing would only fail.
            if ["path", "file"]
                .iter()
                .any(|key| value.get(key).is_some_and(|file| file == ""))
            {
                let _ = self.game.ctx().world.remove_json(entity, name);
                continue;
            }
            if self.wants_asset(name, value) {
                self.waiting.insert(id);
                held_back.push(name.clone());
                continue;
            }
            // The engine despawns an entity whose ground doesn't load.
            if name == "TerrainFile"
                && let Some(path) = value.get("path").and_then(Value::as_str)
                && let Err(why) = self.can_be_ground(path)
            {
                let _ = self.game.ctx().world.remove_json(entity, name);
                self.problems.insert((id, name.clone()), why);
                continue;
            }
            if name == "ScatterFile"
                && let Some(path) = value.get("path").and_then(Value::as_str)
                && let Err(why) = self.show_scatter(id, path)
            {
                let _ = self.game.ctx().world.remove_json(entity, name);
                self.problems.insert((id, name.clone()), why);
                continue;
            }
            let ctx = self.game.ctx();
            // These change with every movement of the mouse.
            if name == "Transform2D" {
                ctx.world.insert(entity, transform::read_2d(value));
                continue;
            } else if name == "Transform3D" {
                ctx.world.insert(entity, transform::read_3d(value));
                continue;
            }
            // Fields the new value leaves out go back to their defaults.
            let _ = ctx.world.remove_json(entity, name);
            let mut named = serde_json::Map::new();
            named.insert(name.clone(), value.clone());
            let loaded = ctx.load_scene_assets(&Value::Object(named)).map_err(|e| e.to_string());
            let set = |ctx: &mut Ctx| {
                ctx.world
                    .set_json(entity, name, value.clone())
                    .map_err(|e| e.to_string())
            };
            // One whose file isn't chosen yet has nothing wrong with it.
            let unset = |field: &str| value.get(field).is_some_and(|file| file == "");
            if let Err(why) = loaded.and_then(|()| set(ctx)) {
                if ["texture", "skeleton", "mesh", "sound"].into_iter().any(unset) {
                    continue;
                }
                self.problems.insert((id, name.clone()), why);
                if let Some(asset) = shown_asset(name, value) {
                    // Something to see and to take hold of, in its place.
                    let pink = json!({ "r": 1.0, "g": 0.25, "b": 0.75, "a": 0.8 });
                    let stand_in = if name == "Model" {
                        json!({ "mesh": "shape:cube", "color": pink })
                    } else {
                        let mut sprite = json!({ "texture": STAND_IN, "color": pink });
                        for field in ["z", "pivot"] {
                            if let Some(value) = value.get(field) {
                                sprite[field] = value.clone();
                            }
                        }
                        sprite
                    };
                    let named = json!({ name: stand_in });
                    let made = ctx.load_scene_assets(&named).is_ok();
                    let _ = made && ctx.world.set_json(entity, name, stand_in).is_ok();
                    self.missing.insert(id, asset.to_string());
                }
            } else if name == "Model" {
                // A game poses its figures by itself; here they stand still.
                let mesh = value.get("mesh").and_then(Value::as_str);
                match mesh.and_then(|mesh| ctx.gfx.try_load_skeleton(mesh).ok()) {
                    Some(skeleton) => {
                        ctx.world.insert(entity, skeleton);
                    }
                    None => {
                        ctx.world.remove::<Skeleton>(entity);
                    }
                }
            }
        }
        if now.is_some() {
            let mut applied = after.clone();
            if !held_back.is_empty() {
                let applied = Arc::make_mut(&mut applied);
                // Until then it shows what it showed, if it did.
                for name in held_back {
                    match before.get(&name).filter(|_| !failed.contains(&name)) {
                        Some(shown) => drop(applied.components.insert(name, shown.clone())),
                        None => drop(applied.components.remove(&name)),
                    }
                }
            }
            self.applied.insert(id, applied);
        }
        match stays && !self.missing.contains_key(&id) {
            true if moved => Became::Moved,
            true => Became::Same,
            false => Became::Other,
        }
    }

    /// Whether `component` must wait for an asset; starts loading it.
    fn wants_asset(&mut self, component: &str, value: &Value) -> bool {
        let mut waits = false;
        for (of, field, kind) in ASSET_FIELDS {
            let Some(name) = value.get(field).and_then(Value::as_str).filter(|_| of == component) else {
                continue;
            };
            let key = (kind, name.to_string());
            match self.loading.get(&key) {
                Some(Loading::Done) => {}
                Some(Loading::Running(_)) => waits = true,
                None => {
                    let group = AssetGroup::new(format!("{kind:?} {name}"));
                    let group = match kind {
                        AssetKind::Texture => group.texture(name),
                        AssetKind::Mesh => group.mesh(name),
                    };
                    let id = self.game.ctx().assets.start_group(group);
                    self.loading.insert(key, Loading::Running(id));
                    waits = true;
                }
            }
        }
        waits
    }

    /// Goes on loading; whether something finished (or failed) just now.
    fn pump_assets(&mut self) -> bool {
        if self.progress().is_none() {
            return false;
        }
        let ctx = self.game.ctx();
        ctx.pump_asset_groups();
        let mut settled = false;
        for state in self.loading.values_mut() {
            if let Loading::Running(group) = state
                && !matches!(ctx.assets.group_state(*group), GroupState::Loading)
            {
                // A failed one is reported when its component is applied.
                *state = Loading::Done;
                settled = true;
            }
        }
        settled
    }

    /// Whether [`draw`](Self::draw) has something to do by itself.
    pub fn is_busy(&self) -> bool {
        self.frames > 0 || self.reading > 0 || self.progress().is_some()
    }

    /// What it is still busy with, in words for whoever waits in vain.
    pub fn busy_with(&self) -> Option<String> {
        let running = |l: &Loading| matches!(l, Loading::Running(_));
        let mut what: Vec<String> = self
            .loading
            .iter()
            .filter(|(_, l)| running(l))
            .map(|((_, n), _)| n.clone())
            .collect();
        if self.reading > 0 {
            what.push(format!("the outlines of {} images", self.reading));
        }
        if self.frames > 0 {
            what.push("drawing it again and again".into());
        }
        (!what.is_empty()).then(|| what.join(", "))
    }

    /// Draws the world through `camera` at `size` pixels, if anything
    /// changed since the last time, and returns the picture. In 3D, `around`
    /// are the entities to draw a line around.
    pub fn draw(
        &mut self,
        camera: &Camera,
        size: [u32; 2],
        scale: f32,
        look: &Look,
        around: Vec<(Id, Color)>,
    ) -> Option<egui::TextureId> {
        let now = Drawn {
            camera: *camera,
            size,
            scale,
            look: *look,
            around,
        };
        if self.drawn.as_ref() != Some(&now) {
            self.frames = self.frames.max(1);
            self.drawn = Some(now);
        }
        if self.progress().is_some() {
            // The engine takes in models piece by piece, in its frames.
            self.frames = self.frames.max(1);
        }
        if self.frames == 0 {
            return self.texture;
        }
        self.frames -= 1;
        self.game.resize(size[0], size[1], scale);
        let (options, solid) = (&look.options, camera.kind == Kind::Solid);
        let unlit = solid && options.shading == Shading::Unlit;
        let ctx = self.game.ctx();
        self.mood.show(ctx, look.background);
        camera.apply(ctx);
        ctx.scene3d.camera.layers = rooms::OPEN;
        let usual = self.mood.before(ctx, options, solid, look.night, look.lamp);
        let mut lights: Vec<Entity> = Vec::new();
        lights.extend(ctx.world.query::<(Entity, &d3::PointLight)>().iter().map(|(e, _)| e));
        lights.extend(ctx.world.query::<(Entity, &d3::SpotLight)>().iter().map(|(e, _)| e));
        for light in lights {
            if ctx.world.is_hidden(light) != unlit {
                ctx.world.set_hidden(light, unlit);
            }
        }
        ctx.debug.show(DebugView::Colliders, options.colliders);
        ctx.debug.show(DebugView::Lights, options.lights);
        ctx.debug.show(DebugView::NavMesh, options.navigation);
        if solid {
            if options.grid {
                grid_3d(ctx, camera, look);
            }
            self.lines(camera, look);
        }
        self.ring(size, scale, solid);
        let ctx = self.game.ctx();
        ctx.views2d.clear();
        ctx.scene3d.views.clear();
        match look.inset {
            Some(Inset {
                rect,
                eye: Eye::Flat { center, zoom },
            }) => {
                let mut eye = ctx.camera;
                eye.rect = rect;
                eye.zoom = zoom;
                eye.look_at(center);
                ctx.views2d.push(d2::View::new(eye).with_clear(look.background));
            }
            Some(Inset {
                rect,
                eye: Eye::Solid { position, turn, view },
            }) => {
                let mut eye = ctx.scene3d.camera;
                eye.rect = rect;
                (eye.position, eye.rotation, eye.fov_y) = (position, turn, view.to_radians());
                eye.near = 0.05;
                eye.layers = rooms::CLOSED;
                // As the game shows it: without the grid and other lines.
                eye.debug_draw = Some(false);
                ctx.scene3d.views.push(d3::View::new(eye));
            }
            None => {}
        }
        for words in &self.words {
            let font = words.font.as_ref().and_then(|name| self.fonts.get(name)?.clone().ok());
            let font = font.unwrap_or(Font::DEFAULT);
            let params = TextParams::default()
                .with_font(font)
                .with_size(words.size)
                .with_halo(false)
                .with_color(words.color);
            let text = match words.width {
                Some(width) => cut(&mut ctx.gfx, &words.text, font, words.size, width),
                None => words.text.as_str().into(),
            };
            let mut at = words.at;
            if words.from_right {
                at.x -= ctx.gfx.measure_text_ex(&text, font, words.size).x;
            }
            ctx.gfx.draw_text_ex(&text, at, params);
        }
        self.dim_layers();
        self.game.frame(std::mem::take(&mut self.passing));
        self.rings.give_back(&mut self.game.ctx().world);
        self.look_for_maps();
        Mood::after(self.game.ctx(), usual);
        let view = self.game.view()?;
        let mut renderer = self.gpu.renderer.write();
        let filter = wgpu::FilterMode::Linear;
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(&self.gpu.device, &view, filter, id),
            None => self.texture = Some(renderer.register_native_texture(&self.gpu.device, &view, filter)),
        }
        self.texture
    }

    /// The font in the file `name`, loaded once.
    fn font(&mut self, name: Option<&str>) -> Result<Font, String> {
        let Some(name) = name else { return Ok(Font::DEFAULT) };
        if let Some(known) = self.fonts.get(name) {
            return known.clone();
        }
        let font = self.game.ctx().gfx.try_load_font(name).map_err(|e| e.to_string());
        self.fonts.insert(name.to_string(), font.clone());
        font
    }

    /// Measures texts in the font of the file `name`, or in the engine's own.
    pub fn measured<T>(&mut self, name: Option<&str>, measure: impl FnOnce(&mut Graphics, Font) -> T) -> T {
        let font = self.font(name).unwrap_or(Font::DEFAULT);
        measure(&mut self.game.ctx().gfx, font)
    }

    /// Has all pictures from now on show `words`; what no font is there for
    /// in the engine's own.
    ///
    /// # Errors
    /// Says why a font can't be read.
    pub fn write(&mut self, words: Vec<Words>) -> Result<(), String> {
        let fonts: BTreeSet<&str> = words.iter().filter_map(|w| w.font.as_deref()).collect();
        let read = fonts.into_iter().try_for_each(|name| self.font(Some(name)).map(drop));
        if self.words != words {
            self.words = words;
            // Letters that are new may come a frame later.
            self.frames = self.frames.max(2);
        }
        read
    }

    /// Plays the sound of file `name`, or stops it if it is what plays.
    pub fn hear(&mut self, name: &str) -> Result<(), String> {
        self.hear_as(name, false)
    }

    /// The same, around and around between its loop points if it `loops`.
    pub fn hear_as(&mut self, name: &str, loops: bool) -> Result<(), String> {
        let ctx = self.game.ctx();
        if let Some((before, sound, playing)) = self.heard.take() {
            let on = ctx.audio.is_playing(playing);
            ctx.audio.stop(playing);
            // Read again next time: the file may have changed.
            ctx.free(sound);
            if on && before == name {
                return Ok(());
            }
        }
        self.game.open_audio();
        let audio = &mut self.game.ctx().audio;
        let sound = audio.try_load_stream(name).map_err(|e| e.to_string())?;
        let params = SoundParams::default().with_looping(loops);
        let playing = audio.play_ex(sound, params);
        self.heard = Some((name.to_string(), sound, playing));
        Ok(())
    }

    /// Plays the sound of file `name` beside all that play already, from
    /// `from` seconds after its start.
    pub fn play_cue(&mut self, name: &str, volume: f32, from: f32) -> Result<(), String> {
        self.game.open_audio();
        let audio = &mut self.game.ctx().audio;
        let known = self.cues.iter().find(|cue| cue.name == name).map(|cue| cue.sound);
        let sound = match known {
            Some(sound) => sound,
            None => audio.try_load_stream(name).map_err(|e| e.to_string())?,
        };
        let playing = audio.play_ex(sound, SoundParams::default().with_volume(volume));
        if from > 0.0 {
            audio.seek(playing, from);
        }
        self.cues.push(Cue {
            name: name.to_string(),
            sound,
            playing,
        });
        Ok(())
    }

    /// Whether any of them still plays: the mixer goes on with the frames.
    pub fn plays_cues(&mut self) -> bool {
        let audio = &mut self.game.ctx().audio;
        let on = self.cues.iter().any(|cue| audio.is_playing(cue.playing));
        if on {
            self.frames = self.frames.max(1);
        }
        on
    }

    /// Stops them all.
    pub fn stop_cues(&mut self) {
        let ctx = self.game.ctx();
        for cue in &self.cues {
            ctx.audio.stop(cue.playing);
        }
        // Read again next time: a file may have changed.
        let mut gone: Vec<Sound> = Vec::new();
        for cue in self.cues.drain(..) {
            if !gone.contains(&cue.sound) {
                gone.push(cue.sound);
                ctx.free(cue.sound);
            }
        }
    }

    /// How far the sound that plays is, in seconds.
    pub fn heard_at(&mut self) -> Option<f32> {
        let (_, _, playing) = self.heard.as_ref()?;
        self.game.ctx().audio.position(*playing)
    }

    /// Goes on with the sound that plays from there, in seconds.
    pub fn hear_from(&mut self, seconds: f32) {
        if let Some((_, _, playing)) = &self.heard {
            self.game.ctx().audio.seek(*playing, seconds);
        }
    }

    /// The file of the sound that plays.
    pub fn heard(&mut self) -> Option<&str> {
        let (name, _, playing) = self.heard.as_ref()?;
        if !self.game.ctx().audio.is_playing(*playing) {
            return None;
        }
        // The mixer notices the end with a frame.
        self.frames = self.frames.max(1);
        Some(name)
    }

    /// Draws the lines around entities, and those of all models as a
    /// wireframe.
    fn lines(&mut self, camera: &Camera, look: &Look) {
        let debug = &mut self.game.ctx().debug;
        let eye = camera.eye();
        // On a surface, a line would be half hidden by it: this is a little
        // nearer to the eye.
        let near = |p: Vec3| p + (eye - p) * 0.0015;
        // Thousands of models would take longer than a frame.
        let mut room = 300_000usize;
        if look.options.shading == Shading::Wireframe {
            let color = Color::rgba(look.line.r, look.line.g, look.line.b, 0.55);
            for body in self.spots.values().filter_map(|s| s.body.as_ref()) {
                room = room.saturating_sub(body.shape.edge_count());
                if room == 0 {
                    break;
                }
                body.shape.lines(&body.at, |a, b| {
                    debug.line(near(a), near(b), color).depth_tested();
                });
            }
        }
        let mut room = 400_000usize;
        let around = self.drawn.as_ref().map_or(&[][..], |d| &d.around);
        let ctx = self.game.ctx();
        // Those of most models come from the picture.
        let around: Vec<_> = (around.iter().copied())
            .filter(|(id, _)| !rings::is_drawn(ctx, *id))
            .collect();
        let debug = &mut ctx.debug;
        // The last ones are the most important.
        for &(id, color) in around.iter().rev() {
            let Some(body) = self.spots.get(&id).and_then(|s| s.body.as_ref()) else {
                continue;
            };
            let mut line = |a: Vec3, b: Vec3| {
                let faint = Color::rgba(color.r, color.g, color.b, color.a * 0.3);
                debug.line(near(a), near(b), faint).width(1.5).on_top();
                debug.line(near(a), near(b), color).width(2.0).depth_tested();
            };
            let cost = body.shape.edge_count();
            if cost <= room {
                room -= cost;
                body.shape.outline(&body.at, eye, line);
            } else if room >= 12 {
                room -= 12;
                let corners = body.shape.box_corners(&body.at);
                for (a, b) in BOX_EDGES {
                    line(corners[a], corners[b]);
                }
            }
        }
    }

    /// Draws the lines around the models that [`lines`](Self::lines) leaves
    /// out.
    fn ring(&mut self, size: [u32; 2], scale: f32, solid: bool) {
        let around = self.drawn.as_ref().map_or(&[][..], |d| &d.around);
        let ctx = self.game.ctx();
        let mut colors: Vec<(Color, Vec<Id>)> = Vec::new();
        for &(id, color) in around.iter().filter(|(id, _)| solid && rings::is_drawn(ctx, *id)) {
            match colors.iter_mut().find(|(c, _)| *c == color) {
                Some((_, ids)) => ids.push(id),
                None => colors.push((color, vec![id])),
            }
        }
        self.rings.draw(ctx, &colors, size, scale);
    }

    /// Lets time pass in the next frame, for clips that play.
    pub fn go_on(&mut self, seconds: f32) {
        self.passing = seconds;
        self.frames = self.frames.max(1);
    }

    /// The light it is shown in.
    pub const fn mood(&self) -> &Mood {
        &self.mood
    }

    /// Shows a level with light by the hour as it is at `hour`.
    pub fn show_hour(&mut self, hour: f32) {
        self.mood.set_hour(hour);
        self.frames = self.frames.max(1);
    }

    /// The engine behind it, for what no level holds. Asks for a new frame.
    pub fn engine(&mut self) -> &mut Ctx {
        self.frames = self.frames.max(2);
        self.game.ctx()
    }

    /// Why its picture doesn't show an entity. Asks for no new frame.
    pub fn why_not_visible(&mut self, id: Id) -> Visibility {
        self.game.ctx().why_not_visible(Entity::from_bits(id))
    }

    /// The entities, for what only looks or says itself what is to be drawn.
    pub fn world(&mut self) -> &mut World {
        &mut self.game.ctx().world
    }

    /// The picture last drawn, to copy it.
    pub fn picture_drawn(&self) -> Option<&wgpu::Texture> {
        self.game.texture()
    }

    /// The engine's 3D camera as last drawn with, for rays and projections
    /// in points from the view's corner.
    pub fn lens(&mut self) -> &d3::Camera {
        &self.game.ctx().scene3d.camera
    }

    /// Lines around what a sprite shows, in the world.
    pub fn outline_2d(&mut self, quad: &Quad) -> Loops {
        self.outlines.of(quad)
    }

    /// The sprite `id` shows and the name of its image, once that is loaded:
    /// of clips, the first frame.
    fn sprite(&mut self, id: Id, entity: &document::Entity) -> Option<(Sprite, String)> {
        let word = |component: &str, field: &str| entity.get(component)?.get(field)?.as_str();
        let ctx = self.game.ctx();
        let own = ctx.world.get::<Sprite>(Entity::from_bits(id)).copied();
        if let Some(file) = word("SpriteAnimator", "file")
            && !self.missing.contains_key(&id)
            && let Ok(clips) = ctx.gfx.try_load_sprite_clips(file)
        {
            let first = clips.names().into_iter().next();
            let clip = word("SpriteAnimator", "clip").map(str::to_string).or(first)?;
            let now = clips.sprite_at(&clip, 0.0)?;
            let (texture, region) = (now.texture, now.region);
            let sprite = Sprite {
                texture,
                region,
                ..own.unwrap_or(now)
            };
            return Some((sprite, file.to_string()));
        }
        let name = word("Sprite", "texture")?;
        let name = if self.missing.contains_key(&id) { STAND_IN } else { name };
        let key = (AssetKind::Texture, name.to_string());
        let there = name == STAND_IN || matches!(self.loading.get(&key), Some(Loading::Done));
        Some((own.filter(|_| there)?, name.to_string()))
    }

    /// The part of model `name` that triangle `face` is of: its name, or its
    /// number where it has none. `None` if the model is all of one.
    pub fn part_of(&mut self, name: &str, face: u32) -> Option<Value> {
        let gfx = &self.game.ctx().gfx;
        let parts = self
            .parts
            .entry(name.to_string())
            .or_insert_with(|| gfx.try_load_mesh_parts(name).unwrap_or_default());
        if parts.len() < 2 {
            return None;
        }
        let at = parts
            .iter()
            .position(|(indices, _)| indices.contains(&face.saturating_mul(3)))?;
        let name = &parts[at].1;
        Some(if name.is_empty() { json!(at) } else { json!(name) })
    }

    /// How high model `name` is, reading it if nothing shows it yet.
    pub fn height_of(&mut self, name: &str) -> Option<f32> {
        let data = self.game.ctx().gfx.try_load_mesh_data(name).ok()?;
        let shape = Shape::new(&data)?;
        Some(shape.max.y - shape.min.y)
    }

    /// Has the figures near `ray` be met where they are drawn: in the clip
    /// and at the time that they show.
    pub fn pose_near(&mut self, ray: &Ray) {
        let ctx = self.game.ctx();
        for (id, spot) in &mut self.spots {
            let Some(body) = &mut spot.body else { continue };
            // An arm may reach out of the sphere around the pose before.
            if ray.sphere(body.center, body.radius * 1.5).is_none() {
                continue;
            }
            let Some(skeleton) = ctx.world.get::<Skeleton>(Entity::from_bits(*id)) else {
                continue;
            };
            let pose = &skeleton.pose[..];
            let known = match &body.posed {
                // One that moves isn't read again for every picture.
                Some(known) => known.pose == pose || known.since.elapsed() < POSE_EVERY,
                None => Skeleton::from_shared(skeleton.shared_joints().clone()).pose[..] == *pose,
            };
            let model = self.applied.get(id).and_then(|e| e.get("Model")?.get("mesh")?.as_str());
            let Some(model) = model.filter(|_| !known) else {
                continue;
            };
            let data = ctx.gfx.try_load_posed_mesh_data(model, skeleton).ok();
            if let Some(shape) = data.and_then(|data| Shape::new(&data)) {
                let (pose, since) = (pose.to_vec(), Instant::now());
                *body = body.clone().in_pose(Arc::new(Posed { pose, shape, since }));
            }
        }
    }

    /// The shape of mesh `name`, once that is loaded.
    fn shape(&mut self, name: &str) -> Option<Arc<Shape>> {
        let built_in = name.starts_with("shape:");
        let key = (AssetKind::Mesh, name.to_string());
        if !built_in && !matches!(self.loading.get(&key), Some(Loading::Done)) {
            return None;
        }
        if let Some(known) = self.shapes.get(name) {
            return known.clone();
        }
        let gfx = &mut self.game.ctx().gfx;
        let data = match gfx.try_load_skeleton(name) {
            // A figure, as it stands at rest.
            Ok(skeleton) => gfx.try_load_posed_mesh_data(name, &skeleton),
            Err(_) => gfx.try_load_mesh_data(name),
        };
        let shape = data.ok().and_then(|data| Shape::new(&data)).map(Arc::new);
        self.shapes.insert(name.to_string(), shape.clone());
        shape
    }
}

/// The image or model component `name` shows, by its value.
fn shown_asset<'v>(name: &str, value: &'v Value) -> Option<&'v str> {
    let field = match name {
        "Sprite" => "texture",
        "Model" => "mesh",
        _ => return None,
    };
    value.get(field)?.as_str()
}

/// How often the shape of a figure that moves is made anew.
const POSE_EVERY: Duration = Duration::from_millis(200);

/// The image that stands in for a missing one.
const STAND_IN: &str = "shape:square";

/// The edges of a box between the corners `Shape::box_corners` gives.
const BOX_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0),
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(id) = self.texture {
            self.gpu.renderer.write().free_texture(&id);
        }
    }
}

/// A sound of an animation, as it was begun.
struct Cue {
    name: String,
    sound: Sound,
    playing: Playing,
}

/// A second, small picture in the same one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inset {
    pub rect: ponko::camera::Viewport,
    pub eye: Eye,
}

/// Where a camera of the game looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eye {
    /// The middle of the picture, and points per unit of the world.
    Flat { center: Vec2, zoom: f32 },
    Solid {
        position: Vec3,
        turn: Quat,
        /// From top to bottom, in degrees.
        view: f32,
    },
}

/// How the views look, from the theme.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    /// What the game's camera sees when it starts, small in a corner.
    pub inset: Option<Inset>,
    pub background: Color,
    /// Without the sky and the fog of a level that has no look of its own.
    pub night: bool,
    /// With a light that gets everywhere, beside those of the level.
    pub lamp: bool,
    pub options: Options,
    pub line: Color,
    pub axes: [Color; 3],
}

/// A line of text in the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub text: String,
    /// Its top, and where it begins, in points.
    pub at: Vec2,
    pub size: f32,
    pub color: Color,
    /// It ends at `at` instead: what is read from the right.
    pub from_right: bool,
    /// The file of its font; the engine's own without one.
    pub font: Option<String>,
    /// It is cut where it gets wider.
    pub width: Option<f32>,
}

/// `text` as far as it fits into `width`, with three dots where it goes on.
fn cut<'t>(gfx: &mut Graphics, text: &'t str, font: Font, size: f32, width: f32) -> Cow<'t, str> {
    if gfx.measure_text_ex(text, font, size).x <= width {
        return text.into();
    }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let part = |count: usize| format!("{}…", text[..ends[count]].trim_end());
    let (mut fits, mut wide) = (0, ends.len());
    while wide - fits > 1 {
        let middle = usize::midpoint(fits, wide);
        if gfx.measure_text_ex(part(middle), font, size).x <= width {
            fits = middle;
        } else {
            wide = middle;
        }
    }
    part(fits).into()
}

/// The size of a square of the ground grid: the step things move by, or
/// ten times that and so on from further away.
pub fn grid_step(camera: &Camera, options: &Options) -> f32 {
    let (step, seen) = match camera.kind {
        Kind::Flat => (options.step_2d, 7.0 / camera.zoom),
        Kind::Solid => (options.step_3d, camera.distance.max(0.1) / 45.0),
    };
    let step = step.max(1e-3);
    step * 10f32.powf((seen / step).log10().ceil().max(0.0))
}

/// The ground grid, hidden by what stands on it.
fn grid_3d(ctx: &mut Ctx, camera: &Camera, look: &Look) {
    let cell = grid_step(camera, &look.options);
    let middle = camera.pivot();
    let center = (middle / (cell * 10.0)).round() * cell * 10.0;
    let half = 40;
    let faint = |alpha: f32| Color::rgba(look.line.r, look.line.g, look.line.b, alpha);
    let reach = half as f32 * cell;
    for i in -half..=half {
        let at = i as f32 * cell;
        // Fading out towards the edge of the grid.
        let near = 1.0 - (i as f32 / half as f32).abs();
        let strong = i % 10 == 0;
        let color = faint(if strong { 0.34 } else { 0.13 } * near.sqrt());
        let (x, z) = (center.x + at, center.z + at);
        if x.abs() > cell * 0.01 {
            ctx.debug
                .line(vec3(x, 0.0, center.z - reach), vec3(x, 0.0, center.z + reach), color)
                .depth_tested();
        }
        if z.abs() > cell * 0.01 {
            ctx.debug
                .line(vec3(center.x - reach, 0.0, z), vec3(center.x + reach, 0.0, z), color)
                .depth_tested();
        }
    }
    let axis = |c: Color| Color::rgba(c.r, c.g, c.b, 0.8);
    ctx.debug
        .line(
            vec3(center.x - reach, 0.0, 0.0),
            vec3(center.x + reach, 0.0, 0.0),
            axis(look.axes[0]),
        )
        .depth_tested();
    ctx.debug
        .line(
            vec3(0.0, 0.0, center.z - reach),
            vec3(0.0, 0.0, center.z + reach),
            axis(look.axes[2]),
        )
        .depth_tested();
}

/// What says where an entity is.
const PLACES: [&str; 5] = ["Transform2D", "Transform3D", "Attached", "Attached3D", "EntityName"];

/// What ties a part to others by the names of its prefab. The stage puts it
/// where it is itself.
const TIES: [&str; 4] = ["Attached", "Attached3D", "SkinOf", "AttachToJoint"];

/// The transforms of an entity that are other ones now, in 2D and in 3D, if
/// nothing else about it is: most of the time, when many are moved.
fn new_places<'e>(before: &document::Entity, now: &'e document::Entity) -> Option<[Option<&'e Value>; 2]> {
    if before.components.len() != now.components.len() {
        return None;
    }
    let mut places = [None; 2];
    for ((was, before), (name, value)) in before.components.iter().zip(&now.components) {
        if was != name {
            return None;
        }
        if before != value {
            let at = ["Transform2D", "Transform3D"].iter().position(|place| place == name)?;
            places[at] = Some(value);
        }
    }
    Some(places)
}

/// Whether a link is as it was but for where it is.
fn moved_only(before: &Arc<document::Entity>, now: &Arc<document::Entity>) -> bool {
    fn rest(e: &document::Entity) -> impl Iterator<Item = (&String, &Value)> {
        e.components.iter().filter(|(name, _)| !PLACES.contains(&name.as_str()))
    }
    Arc::ptr_eq(before, now) || (before.extra == now.extra && rest(before).eq(rest(now)))
}

fn read_file(assets: Option<&Folder>, name: &str) -> Result<Vec<u8>, String> {
    let folder = assets.ok_or("no project is open")?;
    folder
        .path(name)
        .and_then(|path| live::read(&path))
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "the file is missing".to_string(),
            _ => e.to_string(),
        })
}

/// Makes what something shows faint: it is only there for its place. What
/// can't be seen of it isn't drawn either.
fn fade(components: &mut prefabs::Components) {
    const LEFT: f64 = 0.28;
    components.retain(|name, _| !name.starts_with("Collider") && !name.starts_with("RigidBody"));
    for (name, value) in components.iter_mut() {
        if value.get("color").is_none() && matches!(name.as_str(), "Sprite" | "Model") {
            value["color"] = json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 });
        }
        if let Some(color) = value.get_mut("color").and_then(Value::as_object_mut)
            && !name.contains("Light")
        {
            // A model stays solid, whatever its colour: dark, it is out of
            // the way too.
            let (parts, left): (&[&str], _) = match name.as_str() {
                "Model" => (&["r", "g", "b"], 0.4),
                _ => (&["a"], LEFT),
            };
            for part in parts {
                let full = color.get(*part).and_then(Value::as_f64).unwrap_or(1.0);
                color.insert((*part).into(), json!(full * left));
            }
        }
    }
}

/// Something pink where a prefab is that can't be read.
fn stand_in_for(link: &document::Entity) -> document::Entity {
    let mut entity = link.clone();
    let pink = json!({ "r": 1.0, "g": 0.25, "b": 0.75, "a": 0.8 });
    if link.has("Transform3D") {
        let cube = json!({ "mesh": "shape:cube", "color": pink });
        entity.components.insert("Model".into(), cube);
    } else {
        let square = json!({ "texture": STAND_IN, "color": pink });
        entity.components.insert("Sprite".into(), square);
    }
    entity
}

/// Works out where part `i` is, after what it is on.
fn pose(
    parts: &[Part],
    at: &mut [Option<(Option<d2::Transform>, Option<d3::Transform>)>],
    i: usize,
    depth: usize,
) -> (Option<d2::Transform>, Option<d3::Transform>) {
    if let Some(known) = at[i] {
        return known;
    }
    let part = &parts[i];
    // A damaged file could have two parts on each other.
    let on = if depth > parts.len() { 0 } else { part.on };
    let (flat, solid) = pose(parts, at, on, depth + 1);
    let root = at[0].unwrap_or_default();
    let own_2d = part.components.get("Transform2D").map(transform::read_2d);
    let own_3d = part.components.get("Transform3D").map(transform::read_3d);
    let link = |name: &str| part.components.get(name).filter(|_| part.hangs);
    // One without a transform isn't anywhere itself, but what hangs off it
    // still goes along with what it hangs off.
    let flat = match (flat, link("Attached"), own_2d) {
        (Some(on), Some(link), own) => Some(transform::hang_2d(&on, link, &own.unwrap_or_default())),
        (on, _, Some(own)) => Some(on.or(root.0).map_or(own, |on| on.to_world(&own))),
        (_, _, None) => None,
    };
    let solid = match (solid, link("Attached3D"), own_3d) {
        (Some(on), Some(link), _) => Some(transform::hang_3d(&on, link)),
        (on, _, Some(own)) => {
            let there = on.or(root.1).map_or(own, |on| on.to_world(&own));
            let held = part.components.get("HeldItem");
            Some(held.map_or(there, |held| transform::in_hand(&there, held)))
        }
        (_, _, None) => None,
    };
    at[i] = Some((flat, solid));
    (flat, solid)
}

/// A point in a 2D or a 3D level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Flat(Vec2),
    Solid(Vec3),
}
