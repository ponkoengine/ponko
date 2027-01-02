#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]

// The derives of `ponko_macros` name this crate.
extern crate self as ponko_reflect;

#[allow(unused_imports)] // some are the docs' alone
use ponko_base::{error, frame_pool, profile_scope, suggest};

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use ponko_ecs::{Component, ComponentId, Entity, World};
use rayon::prelude::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[doc(hidden)]
pub mod capture;
#[doc(hidden)]
pub mod derived;
#[doc(hidden)]
pub mod hash;
#[doc(hidden)]
pub mod migrate;
#[doc(hidden)]
pub mod names;
mod notes;
#[doc(hidden)]
pub mod parts;
mod save_format;
#[doc(hidden)]
pub mod shape;
pub use capture::WorldCapture;
#[doc(hidden)]
pub use capture::scratch;
#[doc(hidden)]
pub use derived::__derive_reflect;
#[doc(hidden)]
pub use derived::resources::{resource_from_file, stays_in_time};
#[doc(hidden)]
pub use derived::{default_name, name_of, reflect_derived, report_clashes};
pub use hash::{WorldHashParts, world_hash};
#[doc(hidden)]
pub use migrate::{GAME_VERSION, game_version, migrate as migrate_save};
pub use migrate::{Migration, SaveMigrations};
#[doc(hidden)]
pub use ponko_base::floats::{f32_json, from_json, json_f32};
use ponko_base::floats::{f64_json, json_f64, read_json};
#[doc(hidden)]
pub use ponko_base::floats::{to_json, with_short_floats};
pub use save_format::SaveFormat;
#[doc(hidden)]
pub mod schema;

/// A JSON value, as reflection reads and writes it ([`WorldReflect::get_json`],
/// [`WorldReflect::save`], save migrations, ...).
///
/// It is `serde_json::Value` itself under a name that comes with the engine,
/// so a game can name the type without depending on `serde_json`, and values
/// pass to and from `serde_json` code unchanged. Build values with the
/// prelude's `json!`. Which `serde_json` is behind it follows Ponko's
/// compatibility promise for re-exported crates (STABILITY.md); this alias
/// does not change how saved data is written.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::reflect::JsonValue;
///
/// let mut world = World::new();
/// world.reflect::<d2::Transform>();
/// let e = world.spawn((d2::Transform::at(vec2(1.0, 2.0)),));
/// let snapshot: JsonValue = world.entity_json(e).unwrap();
/// assert_eq!(snapshot["Transform2D"]["position"], json!([1.0, 2.0]));
/// ```
pub type JsonValue = Value;

/// A JSON object, as save migrations hand an entity's components to
/// [`Migration::entities`]: `serde_json::Map<String, serde_json::Value>`
/// itself, see [`JsonValue`].
pub type JsonMap = serde_json::Map<String, Value>;

use crate::schema::{SchemaSource, schema_json};
use parts::Part;
#[doc(hidden)]
pub use shape::Form;

/// Why a reflection call failed.
///
/// ```
/// # use ponko::prelude::*;
/// let world = World::new();
/// let e = Entity::from_bits(0);
/// let err = world.get_json(e, "Health").unwrap_err();
/// assert_eq!(err, ponko::reflect::ReflectError::UnknownComponent("Health".into()));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReflectError {
    /// No reflected component has this name.
    UnknownComponent(String),
    /// The entity was despawned (or never existed).
    NoSuchEntity(Entity),
    /// The entity is alive but doesn't have this component.
    MissingComponent {
        /// The entity.
        entity: Entity,
        /// The component's reflected name.
        component: String,
    },
    /// The entity has the component, but it shows a mesh, texture or material
    /// that was made in code: there is no file to name, so it has no JSON
    /// (and saves leave it out).
    MadeInCode {
        /// The entity.
        entity: Entity,
        /// The component's reflected name.
        component: String,
    },
    /// The JSON doesn't fit the component type, or the value can't be written as JSON.
    BadValue {
        /// The component's reflected name.
        component: String,
        /// What didn't fit.
        message: String,
    },
    /// The save can't hold this value, so there is no save: a component of
    /// an entity, or a resource (`entity` is `None`).
    NotSaveable {
        /// The entity whose component it is; `None` for a resource.
        entity: Option<Entity>,
        /// The component's or resource's reflected name.
        name: String,
        /// Why it can't be written.
        message: String,
    },
    /// More than one component type wants this name, so it means none of
    /// them: nothing is read or written by it, and a world with one of them
    /// isn't saved.
    NameClash {
        /// The name.
        name: String,
        /// The Rust types that want it, with their paths.
        types: Vec<String>,
    },
    /// More than one resource type wants this name, so those that reflect
    /// themselves (`#[derive(Resource)]`) aren't reflected: no save has them.
    ResourceNameClash {
        /// The name.
        name: String,
        /// The Rust types that want it, with their paths.
        types: Vec<String>,
    },
    /// No reflected resource has this name.
    UnknownResource(String),
    /// The resource is reflected but not in the world right now.
    MissingResource(String),
    /// The save was written by a newer version of the game: its
    /// `"game_version"` is above the game's [`SaveMigrations::version`].
    NewerSave {
        /// The save's game version.
        saved: u32,
        /// The newest game version this build reads.
        current: u32,
    },
    /// A [`Migration`] step failed on the save.
    Migration {
        /// The version the failing step migrates from (to `from + 1`).
        from: u32,
        /// What failed, with the entity or resource.
        message: String,
    },
}

/// Why a component of [`ReflectError::MadeInCode`] can't be written.
#[doc(hidden)]
pub const MADE_IN_CODE: &str = "its mesh, texture or material was made in code, so there is no file to name";

impl fmt::Display for ReflectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownComponent(name) => match feature_of(name) {
                Some(feature) => write!(
                    f,
                    "`{name}` needs the `{feature}` feature of ponko: add it to the engine's line in Cargo.toml, \
                     `ponko = {{ .., features = [\"{feature}\"] }}`"
                ),
                None => write!(
                    f,
                    "no reflected component named `{name}`: fix the name in the file (names are case-sensitive), or \
                     derive Component, Serialize and Deserialize for the type; a generic type also needs \
                     `world.reflect::<{name}>()` in setup"
                ),
            },
            Self::NameClash { name, types } => {
                let types: Vec<String> = types.iter().map(|t| format!("`{t}`")).collect();
                write!(
                    f,
                    "the components {} are all named `{name}` in saves, prefabs and tools: give one another name with \
                     `#[component(name = \"..\")]`, keep one out with `#[component(no_reflect)]`, or name one from \
                     another crate with `ctx.world.reflect_as::<{}>(\"..\")` in setup",
                    types.join(" and "),
                    types.last().map_or("", |t| t.trim_matches('`')),
                )
            }
            Self::ResourceNameClash { name, types } => {
                let types: Vec<String> = types.iter().map(|t| format!("`{t}`")).collect();
                write!(
                    f,
                    "the resources {} would all be named `{name}` in saves and tools: give yours another name with \
                     `#[resource(name = \"..\")]`, or keep one out with `#[resource(no_reflect)]`",
                    types.join(" and "),
                )
            }
            Self::NoSuchEntity(e) => write!(
                f,
                "entity {} does not exist; use a live entity from this world",
                e.to_bits()
            ),
            Self::MissingComponent { entity, component } => {
                write!(f, "entity {} has no `{component}`", entity.to_bits())
            }
            Self::MadeInCode { entity, component } => write!(
                f,
                "the `{component}` of entity {} has no JSON: {MADE_IN_CODE}",
                entity.to_bits()
            ),
            // `<save>` and `<world>` stand for the file as a whole: no component to name.
            Self::BadValue { component, message } if component.starts_with('<') => write!(f, "{message}"),
            Self::BadValue { component, message } => write!(f, "bad value for `{component}`: {message}"),
            Self::NotSaveable { entity, name, message } => {
                match entity {
                    Some(e) => write!(f, "`{name}` on entity {} can't be saved: {message}", e.to_bits())?,
                    None => write!(f, "resource `{name}` can't be saved: {message}")?,
                }
                // serde_json's words for a map key that isn't text or a number.
                if message.contains("key must be a string") {
                    f.write_str(
                        "; a map's keys have to be text or whole numbers: save the map as a list of pairs \
                         (see \"What can't be saved\" in the guide's Saves and settings)",
                    )?;
                }
                Ok(())
            }
            Self::UnknownResource(name) => write!(
                f,
                "no reflected resource named `{name}`: fix the name in the file (names are case-sensitive), or derive \
                 Resource, Serialize and Deserialize for the type"
            ),
            Self::MissingResource(name) => write!(
                f,
                "resource `{name}` is not in the world; call world.insert_resource first"
            ),
            Self::NewerSave { saved, current } => write!(
                f,
                "the save is from a newer version of the game (game save version {saved}; this build reads up to {current})"
            ),
            Self::Migration { from, message } => write!(
                f,
                "migrating the save from game save version {from} to {}: {message}",
                from + 1
            ),
        }
    }
}

impl std::error::Error for ReflectError {}

impl From<ReflectError> for crate::error::Error {
    fn from(e: ReflectError) -> Self {
        use ReflectError as R;
        let kind = match &e {
            R::NameClash { .. } | R::ResourceNameClash { .. } => crate::error::ErrorKind::Invalid,
            R::UnknownComponent(_) | R::MissingComponent { .. } | R::UnknownResource(_) | R::MissingResource(_) => {
                crate::error::ErrorKind::NotFound
            }
            R::NoSuchEntity(_) => crate::error::ErrorKind::BadHandle,
            R::BadValue { .. } | R::NotSaveable { .. } | R::MadeInCode { .. } | R::Migration { .. } => {
                crate::error::ErrorKind::Json
            }
            R::NewerSave { .. } => crate::error::ErrorKind::Unsupported,
        };
        Self::new(kind, e.to_string())
    }
}

type GetFn = Arc<dyn Fn(&World, Entity) -> Option<Result<Value, String>> + Send + Sync>;
type SetFn = Arc<dyn Fn(&mut World, Entity, Value) -> Result<(), String> + Send + Sync>;
type SpawnFn = Arc<dyn Fn(&mut World, Value) -> Result<Entity, String> + Send + Sync>;
type RemoveFn = Arc<dyn Fn(&mut World, Entity) -> bool + Send + Sync>;
type CheckFn = Arc<dyn Fn(&Value) -> Result<(), String> + Send + Sync>;
type SpawnAtFn = Arc<dyn Fn(&mut World, Entity, Value) -> Result<bool, String> + Send + Sync>;

/// `format` field of world saves.
const SAVE_FORMAT: &str = "ponko-world";
/// The `"format"` of a prefab.
#[doc(hidden)]
pub const PREFAB_FORMAT: &str = "ponko-prefab";
/// Version of the save layout; bumped when it changes incompatibly.
const SAVE_VERSION: u64 = 1;

/// Whether a save builds each entity's JSON on the frame pool. Natively it
/// does. In a web build with threads it stays on the calling thread: the
/// JSON is many small allocations, and the browser's threads share the
/// standard allocator's one lock, so the frame pool's workers made it 17
/// times slower than the page's thread alone (700 ms against 41 ms in the
/// threads fixture, book/src/web-threads.md). With one heap per thread
/// (`--cfg ponko_web_thread_heaps`) the workers are faster again (40 ms
/// against 61 ms there), so such a build shares it out.
const SAVE_SHARED: bool =
    !cfg!(all(target_arch = "wasm32", target_feature = "atomics")) || cfg!(ponko_web_thread_heaps);
/// Entity slots a save may use beyond its own entities, for the gaps that
/// despawns leave: 2^22 slots, about 64 MiB of slot table and free list at worst.
const LOAD_SPARE_SLOTS: usize = 1 << 22;
/// Entity slots a save may use per entity it holds, on top of the spare ones.
const LOAD_SLOTS_PER_ENTITY: usize = 8;

/// How many times [`WorldReflect::load`] has replaced this world's entities.
/// A private resource, never saved: services that link outside state to
/// entity ids (physics bodies) compare it to the count they last saw and
/// drop those links when it moved, because a load may give an old id to a
/// different entity.
#[doc(hidden)]
pub struct WorldLoads(pub(crate) u64);

/// The [`WorldLoads`] count of `world` (0 if it was never loaded into).
#[doc(hidden)]
pub fn world_loads(world: &World) -> u64 {
    world.get_resource::<WorldLoads>().map_or(0, |l| l.0)
}

/// Whether the entities kept from earlier calls with this `seen` are gone,
/// their ids perhaps given to others: a load replaced the world's entities,
/// or `world` is another one. `false` on the first call.
#[doc(hidden)]
pub fn entities_replaced(world: &World, seen: &mut Option<(u64, u64)>) -> bool {
    let now = (world.id(), world_loads(world));
    seen.replace(now).is_some_and(|seen| seen != now)
}

/// Leaves its entity out of world saves: [`WorldReflect::save`] skips
/// every entity that has it, and so do the saves built on it
/// (`Ctx::save_world`,
/// `save_scene`, the editor and the
/// control endpoint's `world.save`). Loading a save replaces every entity,
/// these too, so the game spawns them again after a load.
///
/// For what the game rebuilds from its own files rather than from a save:
/// `Ctx::spawn_level` puts it on everything
/// it spawns except the objects spawned as prefabs (see
/// `LevelOptions::without_saved_objects`).
/// It isn't reflected itself, so it is never in a save, scene or prefab.
///
/// These entities are still part of the game's state: they count in the
/// [`world_hash`], and every peer of a lockstep game has the same ones. What
/// is only made from other state, and may differ between peers, is spawned
/// with [`World::spawn_derived`](ponko_ecs::World::spawn_derived) instead.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::reflect::NotSaved;
///
/// let mut world = World::new();
/// world.reflect::<ponko::d2::Transform>();
/// world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),)); // the player
/// world.spawn((ponko::d2::Transform::default(), NotSaved)); // scenery from a file
/// assert_eq!(world.save().unwrap()["entities"].as_array().unwrap().len(), 1);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component)]
#[component(no_reflect)]
pub struct NotSaved;

/// What reflection knows about one component type.
#[derive(Clone)]
struct Reflected {
    name: String,
    /// The Rust type name, or the component name for field-described components.
    type_name: String,
    get: GetFn,
    set: SetFn,
    spawn: SpawnFn,
    spawn_at: SpawnAtFn,
    check: CheckFn,
    remove: RemoveFn,
    /// Makes the world know the type; nothing for field-described
    /// components, which have an id already.
    register: fn(&mut World),
    /// `None` for field-described components, whose fields say it.
    form: Option<Form>,
}

/// Who asked for a component to be reflected.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Its derive.
    Derive,
    /// A call of the game's or the engine's.
    Call,
}

type ResGetFn = Arc<dyn Fn(&World) -> Option<Result<Value, String>> + Send + Sync>;
type ResSetFn = Arc<dyn Fn(&mut World, Value) -> Result<(), String> + Send + Sync>;

/// What reflection knows about one resource type.
#[derive(Clone)]
struct ReflectedResource {
    name: String,
    type_name: String,
    get: ResGetFn,
    set: ResSetFn,
    check: CheckFn,
    form: Option<Form>,
}

/// The reflected components and resources of a world, stored in it as a resource.
///
/// A [`WorldCapture`] saves from a copy of the world that holds a clone of
/// this and of the resources the reflected getters read (see
/// `capture::copy_context`): a getter that reads another resource must
/// have it added there.
#[derive(Clone, Default)]
#[doc(hidden)]
pub struct Registry {
    list: Vec<Reflected>,
    /// Without the names in `clashes`.
    by_name: HashMap<String, usize>,
    /// Names that several components want, with their places in `list`.
    clashes: HashMap<String, Vec<usize>>,
    /// The types in `list` that came from their derive, by type name.
    derived: std::collections::HashSet<String>,
    /// Names given with `reflect_as`, by type name.
    renamed: HashMap<String, String>,
    /// Components and resources a save's log line already named.
    told: derived::Told,
    /// The types in `resources` that came from their derive, by type name.
    derived_resources: std::collections::HashSet<String>,
    /// Names that a resource that reflects itself couldn't have.
    resource_clashes: derived::resources::ResourceClashes,
    /// The types in `resources` that saves don't have, by type name.
    not_saved: std::collections::HashSet<String>,
    resources: Vec<ReflectedResource>,
    resource_by_name: HashMap<String, usize>,
    /// Field layouts of components described with `reflect_fields`, by id:
    /// how tools read C events of those types.
    layouts: HashMap<ComponentId, Arc<FieldLayout>>,
    /// Schemas of components that don't come from the type itself
    /// (`describe_component`, `reflect_fields`), by name.
    schemas: HashMap<String, (ValueSchema, SchemaSource)>,
    /// The same for reflected resources.
    resource_schemas: HashMap<String, (ValueSchema, SchemaSource)>,
    /// How [`world_hash`] reads a reflected component without making JSON,
    /// by name. A component without one is hashed through its JSON.
    pub hashers: HashMap<String, hash::HashFn>,
    /// The same for reflected resources.
    resource_hashers: HashMap<String, hash::HashFn>,
}

impl Registry {
    /// Lists `c`. If its name is taken, the name becomes a clash: nobody has
    /// it, and what needs it says so.
    fn add(&mut self, c: Reflected) {
        self.list.push(c);
        self.take_name(self.list.len() - 1);
    }

    /// Gives entry `i` the name it says it has.
    fn take_name(&mut self, i: usize) {
        let name = self.list[i].name.clone();
        if let Some(types) = self.clashes.get_mut(&name) {
            types.push(i);
        } else if let Some(first) = self.by_name.remove(&name) {
            // What is known by name alone could be either's.
            self.schemas.remove(&name);
            self.hashers.remove(&name);
            self.clashes.insert(name, vec![first, i]);
        } else {
            self.by_name.insert(name, i);
        }
    }

    /// Renames entry `i`; the name it had goes to the other type that wants
    /// it, if one is left.
    fn rename(&mut self, i: usize, name: &str) {
        let old = std::mem::replace(&mut self.list[i].name, name.to_string());
        if let Some(types) = self.clashes.get_mut(&old) {
            types.retain(|&t| t != i);
            if let [only] = types[..] {
                self.clashes.remove(&old);
                self.by_name.insert(old, only);
            }
        } else {
            self.by_name.remove(&old);
            if let Some(schema) = self.schemas.remove(&old) {
                self.schemas.insert(name.to_string(), schema);
            }
            if let Some(hasher) = self.hashers.remove(&old) {
                self.hashers.insert(name.to_string(), hasher);
            }
        }
        self.take_name(i);
    }
}

/// Reflects `T`, as `name` if given (else as its derive or its type says).
#[track_caller]
fn add<T: Component + Serialize + DeserializeOwned>(world: &mut World, name: Option<&str>, source: Source) {
    let type_name = std::any::type_name::<T>();
    if world.get_resource::<Registry>().is_none() {
        world.insert_resource(Registry::default());
    }
    let reg = world.resource_mut::<Registry>();
    let known = reg.list.iter().position(|c| c.type_name == type_name);
    let name = match (name, known) {
        (Some(name), _) => name.to_string(),
        (None, Some(_)) => return,
        (None, None) => default_name::<T>(),
    };
    if known.is_some_and(|i| reg.list[i].name == name) {
        return;
    }
    // Two calls that disagree are a mistake at the second. A component that
    // reflected itself isn't: the game may be about to rename one.
    if source == Source::Call
        && let Some(&i) = reg.by_name.get(&name)
        && !reg.derived.contains(&reg.list[i].type_name)
    {
        panic!(
            "World::reflect: `{type_name}` and `{}` would both be named `{name}`: give one another name with \
             `#[component(name = \"..\")]`, or `world.reflect_as::<{type_name}>(\"..\")` for a type from another crate",
            reg.list[i].type_name
        );
    }
    if let Some(i) = known {
        reg.rename(i, &name);
        reg.renamed.insert(type_name.to_string(), name);
        return;
    }
    if name != default_name::<T>() {
        reg.renamed.insert(type_name.to_string(), name.clone());
    }
    if source == Source::Derive {
        reg.derived.insert(type_name.to_string());
    }
    reg.add(Reflected {
        name: name.clone(),
        type_name: type_name.to_string(),
        get: Arc::new(get::<T>),
        set: Arc::new(set::<T>),
        spawn: Arc::new(spawn::<T>),
        spawn_at: Arc::new(spawn_at::<T>),
        check: Arc::new(check::<T>),
        remove: Arc::new(remove::<T>),
        register: register::<T>,
        form: Some(Form::of::<T>()),
    });
    if reg.by_name.contains_key(&name) {
        reg.hashers.insert(name, hash::of::<T>());
    }
}

/// Reflects resource `R`, as `name` if given, else as its type's.
#[track_caller]
fn add_resource<R: Send + Sync + 'static + Serialize + DeserializeOwned>(
    world: &mut World,
    name: Option<&str>,
    source: Source,
) {
    let type_name = std::any::type_name::<R>();
    let reg = registry_mut(world);
    if reg.resources.iter().any(|r| r.type_name == type_name) {
        return;
    }
    let name = name.map_or_else(|| short_name(type_name), str::to_string);
    if source == Source::Call
        && let Some(&i) = reg.resource_by_name.get(&name)
        && !reg.derived_resources.contains(&reg.resources[i].type_name)
    {
        panic!(
            "World::reflect_resource: `{type_name}` and `{}` would both be named `{name}`",
            reg.resources[i].type_name
        );
    }
    let listed = reg.add_resource(
        ReflectedResource {
            name: name.clone(),
            type_name: type_name.to_string(),
            get: Arc::new(get_resource::<R>),
            set: Arc::new(set_resource::<R>),
            check: Arc::new(check::<R>),
            form: Some(Form::of::<R>()),
        },
        source,
    );
    if listed {
        reg.resource_hashers.insert(name, hash::of_resource::<R>());
    }
}

fn register<T: Component>(world: &mut World) {
    world.register::<T>();
}

/// Makes `world` know the component with Rust type name `type_name`, if it
/// is reflected or derives `Component`. A world otherwise learns of a type
/// from its first entity with one.
#[doc(hidden)]
pub fn register_by_type_name(world: &mut World, type_name: &str) {
    let reflected = registry(world).and_then(|reg| reg.list.iter().find(|c| c.type_name == type_name));
    if let Some(register) = reflected
        .map(|c| c.register)
        .or_else(|| derived::register_of(type_name))
    {
        register(world);
    }
}

/// The world's registry, made if there is none.
#[doc(hidden)]
pub fn registry_mut(world: &mut World) -> &mut Registry {
    if world.get_resource::<Registry>().is_none() {
        world.insert_resource(Registry::default());
    }
    world.resource_mut::<Registry>()
}

/// How a component that holds a handle (a texture, a mesh) is written: as
/// `J`, which names the file.
#[doc(hidden)]
pub struct ByFile<T, J> {
    /// `None` if it can't be: what it holds was made in code.
    #[doc(hidden)]
    pub write: fn(&World, &T) -> Option<Result<Value, String>>,
    #[doc(hidden)]
    pub read: fn(&World, Value) -> Result<T, String>,
    /// Whether a value reads, as far as can be said without the files.
    #[doc(hidden)]
    pub check: fn(&Value) -> Result<(), String>,
    /// If `J` itself can't say it all.
    #[doc(hidden)]
    pub shape: Option<fn() -> ValueSchema>,
    #[doc(hidden)]
    pub json: std::marker::PhantomData<fn() -> J>,
}

impl<T, J: DeserializeOwned> ByFile<T, J> {
    #[doc(hidden)]
    pub fn new(
        write: fn(&World, &T) -> Option<Result<Value, String>>,
        read: fn(&World, Value) -> Result<T, String>,
    ) -> Self {
        Self {
            write,
            read,
            check: check::<J>,
            shape: None,
            json: std::marker::PhantomData,
        }
    }
}

/// Reflects `T` as `name`, written as `how` says. Nothing happens if it is
/// reflected already.
#[doc(hidden)]
pub fn add_by_file<T: Component, J: Serialize + DeserializeOwned>(world: &mut World, name: &str, how: &ByFile<T, J>) {
    let reg = registry_mut(world);
    let type_name = std::any::type_name::<T>();
    if reg.list.iter().any(|c| c.type_name == type_name) {
        return;
    }
    let (write, read) = (how.write, how.read);
    let mut form = Form::of::<J>().named(std::any::type_name::<T>);
    if let Some(shape) = how.shape {
        form = form.shaped(shape);
    }
    reg.add(Reflected {
        name: name.into(),
        type_name: type_name.into(),
        get: Arc::new(move |w: &World, e| w.get::<T>(e).and_then(|v| write(w, v))),
        set: Arc::new(move |w: &mut World, e, v| {
            let value = read(w, v)?;
            w.insert(e, value);
            Ok(())
        }),
        spawn: Arc::new(move |w: &mut World, v| {
            let value = read(w, v)?;
            Ok(w.spawn((value,)))
        }),
        spawn_at: Arc::new(move |w: &mut World, e, v| {
            let value = read(w, v)?;
            Ok(w.spawn_at(e, (value,)))
        }),
        check: Arc::new(how.check),
        remove: Arc::new(remove::<T>),
        register: register::<T>,
        form: Some(form),
    });
}

/// The name of foreign component `id`, if it's described with `reflect_fields`.
#[doc(hidden)]
pub fn raw_name(world: &World, id: ComponentId) -> Option<&str> {
    Some(registry(world)?.layouts.get(&id)?.component.as_str())
}

/// The name and JSON of a value of foreign component `id` (one described
/// with `reflect_fields`), or `None` if it isn't described.
///
/// # Safety
/// `p` points to a value of that component (its registered size, readable).
#[doc(hidden)]
pub unsafe fn raw_json(world: &World, id: ComponentId, p: *const u8) -> Option<(&str, Value)> {
    let layout = registry(world)?.layouts.get(&id)?;
    // SAFETY: forwarded.
    Some((layout.component.as_str(), unsafe { layout.read(p) }))
}

fn get_resource<R: Send + Sync + 'static + Serialize>(world: &World) -> Option<Result<Value, String>> {
    world.get_resource::<R>().map(to_json)
}

fn set_resource<R: Send + Sync + 'static + DeserializeOwned>(world: &mut World, value: Value) -> Result<(), String> {
    let value: R = from_json(value)?;
    world.insert_resource(value);
    Ok(())
}

fn get<T: Component + Serialize>(world: &World, e: Entity) -> Option<Result<Value, String>> {
    world.get::<T>(e).map(to_json)
}

fn set<T: Component + DeserializeOwned>(world: &mut World, e: Entity, value: Value) -> Result<(), String> {
    let value: T = from_json(value)?;
    world.insert(e, value);
    Ok(())
}

fn spawn<T: Component + DeserializeOwned>(world: &mut World, value: Value) -> Result<Entity, String> {
    let value: T = from_json(value)?;
    Ok(world.spawn((value,)))
}

fn spawn_at<T: Component + DeserializeOwned>(world: &mut World, e: Entity, value: Value) -> Result<bool, String> {
    let value: T = from_json(value)?;
    Ok(world.spawn_at(e, (value,)))
}

#[doc(hidden)]
pub fn check<T: DeserializeOwned>(value: &Value) -> Result<(), String> {
    read_json::<T>(value).map(drop)
}

fn remove<T: Component>(world: &mut World, e: Entity) -> bool {
    world.remove::<T>(e).is_some()
}

/// `my_game::Slot<my_game::items::Key>` → `Slot<Key>`: every path in the type's
/// name (also in generic arguments, tuples and arrays) as its last segment.
#[doc(hidden)]
pub fn short_name(type_name: &str) -> String {
    let mut out = String::with_capacity(type_name.len());
    // Where the path being read starts in `out`, and the ones around it.
    let (mut start, mut around) = (0, Vec::new());
    let mut rest = type_name.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            ':' if rest.peek() == Some(&':') => {
                rest.next();
                out.truncate(start);
            }
            '<' | '(' | '[' => {
                out.push(c);
                around.push(start);
                start = out.len();
            }
            // Not the arrow of `fn(A) -> B`.
            '>' | ')' | ']' if !out.ends_with('-') => {
                out.push(c);
                start = around.pop().unwrap_or(0);
            }
            c => {
                out.push(c);
                if !(c.is_alphanumeric() || c == '_') {
                    start = out.len();
                }
            }
        }
    }
    out
}

/// The name to look `name` up by when nothing has it as it is: up to 0.2 a
/// generic type was saved with the paths of its arguments
/// (`State<my_game::Screen>`). None for a name that can't be one of those.
fn name_without_paths(name: &str) -> Option<String> {
    let generic = name.find('<')?;
    let old = !name[..generic].contains("::") && name[generic..].contains("::");
    old.then(|| short_name(name))
}

/// Fields present in `patch` replace those in `base`; nested objects merge
/// the same way. Anything else (numbers, arrays, ...) is replaced whole.
#[doc(hidden)]
pub fn merge(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (k, v) in patch {
                match base.get_mut(&k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        base.insert(k, v);
                    }
                }
            }
        }
        (base, patch) => *base = patch,
    }
}

/// [`merge`] into a whole component or resource, except that another variant
/// of an enum replaces the old one. Serde writes a variant with data as an
/// object with one key, which looks like a map with one entry; `check` (does
/// this value read?) tells them apart: a map takes both keys, an enum doesn't.
fn merge_value(base: &mut Value, patch: Value, check: &CheckFn) {
    let mut spots = Vec::new();
    one_key_swaps(base, &patch, &mut String::new(), &mut spots);
    spots.retain(|(at, new)| {
        let mut both = base.clone();
        if let Some(slot) = both.pointer_mut(at) {
            merge(slot, new.clone());
        }
        check(&both).is_err()
    });
    merge(base, patch);
    for (at, new) in spots {
        if let Some(slot) = base.pointer_mut(&at) {
            *slot = new;
        }
    }
}

/// The places (JSON pointers) where `base` and `patch` are objects with one,
/// different key, with the patch's value.
fn one_key_swaps(base: &Value, patch: &Value, at: &mut String, out: &mut Vec<(String, Value)>) {
    let (Value::Object(old), Value::Object(new)) = (base, patch) else {
        return;
    };
    if old.len() == 1 && new.len() == 1 && old.keys().ne(new.keys()) {
        out.push((at.clone(), patch.clone()));
        return;
    }
    for (key, new) in new {
        if let Some(old) = old.get(key) {
            let len = at.len();
            at.push('/');
            at.push_str(&key.replace('~', "~0").replace('/', "~1"));
            one_key_swaps(old, new, at, out);
            at.truncate(len);
        }
    }
}

/// The type of a field in [`WorldReflect::reflect_fields`], and how it looks
/// in JSON.
///
/// ```
/// # use ponko::prelude::*;
/// assert_eq!(ponko::reflect::FieldType::Vec2.size(), 8);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
#[non_exhaustive]
pub enum FieldType {
    /// A JSON number.
    F32,
    /// A JSON number.
    F64,
    /// A JSON integer.
    I8,
    /// A JSON integer.
    I16,
    /// A JSON integer.
    I32,
    /// A JSON integer.
    I64,
    /// A JSON integer, 0 to 255.
    U8,
    /// A JSON integer, 0 to 65535.
    U16,
    /// A JSON integer, 0 or more.
    U32,
    /// A JSON integer, 0 or more.
    U64,
    /// One byte, 0 or 1; `true`/`false` in JSON (other bytes read as `true`).
    Bool,
    /// Two `f32`, `[x, y]` in JSON like `Vec2`.
    Vec2,
    /// Four `f32`, `{ "r", "g", "b", "a" }` in JSON.
    Color,
    /// An entity id as 64 bits, a JSON number like a reflected [`Entity`].
    Entity,
    /// A text in so many bytes, UTF-8 that ends at the first zero byte, as a
    /// C `char name[24]` holds it; a string in JSON. One that needs all the
    /// bytes or more is an error.
    Text(u16),
}

impl FieldType {
    /// Bytes the field takes.
    ///
    /// ```
    /// use ponko::reflect::FieldType;
    /// assert_eq!(FieldType::F32.size(), 4);
    /// assert_eq!(FieldType::Vec2.size(), 8);
    /// assert_eq!(FieldType::Color.size(), 16);
    /// ```
    #[must_use]
    pub fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 | Self::Bool => 1,
            Self::I16 | Self::U16 => 2,
            Self::F32 | Self::I32 | Self::U32 => 4,
            Self::F64 | Self::I64 | Self::U64 | Self::Entity | Self::Vec2 => 8,
            Self::Color => 16,
            Self::Text(bytes) => bytes as usize,
        }
    }
}

/// The text in `bytes`, up to the first zero.
fn text_in(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or_default()
}

/// One field of a component described with [`WorldReflect::reflect_fields`].
///
/// ```
/// # use ponko::prelude::*;
/// let f = ponko::reflect::Field::new("speed", ponko::reflect::FieldType::F32, 8);
/// assert_eq!((f.name.as_str(), f.offset), ("speed", 8));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The JSON key.
    pub name: String,
    /// How the bytes are read and written.
    pub ty: FieldType,
    /// Byte offset in the component.
    pub offset: usize,
    /// What tools should know of it: help, a range, a unit.
    pub notes: FieldNotes,
}

impl Field {
    /// A field named `name` (the JSON key) of type `ty` at byte `offset`.
    pub fn new(name: impl Into<String>, ty: FieldType, offset: usize) -> Self {
        Self {
            name: name.into(),
            ty,
            offset,
            notes: FieldNotes::default(),
        }
    }

    /// The field with `notes` for tools, as `#[field(..)]` gives them to a
    /// Rust component's.
    #[must_use]
    pub fn notes(mut self, notes: FieldNotes) -> Self {
        self.notes = notes;
        self
    }
}

/// Checked fields of one component, and its size.
struct FieldLayout {
    component: String,
    size: usize,
    fields: Vec<Field>,
    /// What a new one is, `size` bytes; zeros until somebody says.
    default: std::sync::OnceLock<Vec<u8>>,
}

macro_rules! num {
    ($p:expr, $t:ty) => {
        // SAFETY: the caller's pointer covers the field (checked in `new`); any bits are a valid $t.
        Value::from(unsafe { $p.cast::<$t>().read_unaligned() })
    };
}

impl FieldLayout {
    #[track_caller]
    fn new(component: &str, size: usize, fields: &[Field]) -> Self {
        let mut names = std::collections::HashSet::new();
        for f in fields {
            assert!(
                f.offset.checked_add(f.ty.size()).is_some_and(|end| end <= size),
                "World::reflect_fields: field `{}` of `{component}` (offset {}, {} bytes) doesn't fit in {size} bytes",
                f.name,
                f.offset,
                f.ty.size()
            );
            assert!(
                names.insert(f.name.as_str()),
                "World::reflect_fields: `{component}` has two fields named `{}`",
                f.name
            );
        }
        Self {
            component: component.to_string(),
            size,
            fields: fields.to_vec(),
            default: std::sync::OnceLock::new(),
        }
    }

    /// The bytes of a new value.
    fn blank(&self) -> Vec<u8> {
        self.default.get().cloned().unwrap_or_else(|| vec![0; self.size])
    }

    fn default_json(&self) -> Value {
        // SAFETY: `size` bytes.
        unsafe { self.read(self.blank().as_ptr()) }
    }

    /// The value at `p` as JSON.
    ///
    /// # Safety
    /// `p` points to `size` readable bytes.
    unsafe fn read(&self, p: *const u8) -> Value {
        let mut out = serde_json::Map::with_capacity(self.fields.len());
        for f in &self.fields {
            // SAFETY: inside the value (checked in `new`).
            let p = unsafe { p.add(f.offset) };
            let v = match f.ty {
                // SAFETY: as in `num!`.
                FieldType::F32 => f32_json(unsafe { p.cast::<f32>().read_unaligned() }),
                // SAFETY: as in `num!`.
                FieldType::F64 => f64_json(unsafe { p.cast::<f64>().read_unaligned() }),
                FieldType::I8 => num!(p, i8),
                FieldType::I16 => num!(p, i16),
                FieldType::I32 => num!(p, i32),
                FieldType::I64 => num!(p, i64),
                FieldType::U8 => num!(p, u8),
                FieldType::U16 => num!(p, u16),
                FieldType::U32 => num!(p, u32),
                FieldType::U64 => num!(p, u64),
                // As a Rust `Entity` is written: files may name entities.
                FieldType::Entity => {
                    // SAFETY: as in `num!`.
                    let e = Entity::from_bits(unsafe { p.cast::<u64>().read_unaligned() });
                    to_json(&e).unwrap_or(Value::Null)
                }
                // SAFETY: as in `num!`; read as a byte, so any value is fine.
                FieldType::Bool => Value::from(unsafe { p.read() } != 0),
                FieldType::Vec2 => {
                    // SAFETY: as in `num!`.
                    let [x, y] = [0, 4].map(|o| unsafe { p.add(o).cast::<f32>().read_unaligned() });
                    Value::Array(vec![f32_json(x), f32_json(y)])
                }
                FieldType::Color => {
                    // SAFETY: as in `num!`.
                    let [r, g, b, a] = [0, 4, 8, 12].map(|o| unsafe { p.add(o).cast::<f32>().read_unaligned() });
                    serde_json::json!({ "r": f32_json(r), "g": f32_json(g), "b": f32_json(b), "a": f32_json(a) })
                }
                FieldType::Text(n) => {
                    // SAFETY: the caller's pointer covers the field (checked in `new`).
                    let bytes = unsafe { std::slice::from_raw_parts(p, n as usize) };
                    Value::from(String::from_utf8_lossy(text_in(bytes)))
                }
            };
            out.insert(f.name.clone(), v);
        }
        Value::Object(out)
    }

    /// The bytes for `value`: from `current` (or a new one) with the given fields written.
    fn bytes(&self, current: Option<*const u8>, value: &Value) -> Result<Vec<u8>, String> {
        let Value::Object(map) = value else {
            return Err(format!("expected an object with the fields of `{}`", self.component));
        };
        let mut bytes = self.blank();
        if let Some(p) = current {
            // SAFETY: `p` is a live value of this component, `size` bytes.
            unsafe { std::ptr::copy_nonoverlapping(p, bytes.as_mut_ptr(), self.size) };
        }
        write_fields(&self.component, &self.fields, map, &mut bytes)?;
        Ok(bytes)
    }
}

/// Writes the fields in `map` into `bytes`, a `what`.
fn write_fields(
    what: &str,
    fields: &[Field],
    map: &serde_json::Map<String, Value>,
    bytes: &mut [u8],
) -> Result<(), String> {
    for (key, v) in map {
        let Some(f) = fields.iter().find(|f| f.name == *key) else {
            let known: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
            return Err(format!("`{what}` has no field `{key}` (fields: {})", known.join(", ")));
        };
        let at = &mut bytes[f.offset..f.offset + f.ty.size()];
        write_field(f, v, at).map_err(|e| format!("field `{key}`: {e}"))?;
    }
    Ok(())
}

/// Reads entry `index` of a file's list into `bytes`, a plain C struct with
/// these `fields`: those the entry leaves out stay as they are. A single
/// field without a name is the entry itself, for a list of numbers.
#[doc(hidden)]
pub fn read_entry(index: usize, entry: &Value, fields: &[Field], bytes: &mut [u8]) -> Result<(), String> {
    let result = match (fields, entry) {
        ([only], _) if only.name.is_empty() => {
            write_field(only, entry, &mut bytes[only.offset..only.offset + only.ty.size()])
        }
        (_, Value::Object(map)) => write_fields("entry", fields, map, bytes),
        _ => Err("expected an object".to_string()),
    };
    result.map_err(|e| format!("entry {index}: {e}"))
}

fn write_field(f: &Field, v: &Value, at: &mut [u8]) -> Result<(), String> {
    fn int<T: TryFrom<i64> + TryFrom<u64>>(v: &Value) -> Result<T, String> {
        let bad = || format!("expected an integer that fits, got {v}");
        match (v.as_i64(), v.as_u64()) {
            (_, Some(u)) => T::try_from(u).map_err(|_| bad()),
            (Some(i), _) => T::try_from(i).map_err(|_| bad()),
            _ => Err(bad()),
        }
    }
    fn float(v: &Value) -> Result<f32, String> {
        json_f32(v).ok_or_else(|| format!("expected a number, got {v}"))
    }
    match f.ty {
        FieldType::F32 => at.copy_from_slice(&float(v)?.to_ne_bytes()),
        FieldType::F64 => {
            let v = json_f64(v).ok_or_else(|| format!("expected a number, got {v}"))?;
            at.copy_from_slice(&v.to_ne_bytes());
        }
        FieldType::I8 => at.copy_from_slice(&int::<i8>(v)?.to_ne_bytes()),
        FieldType::I16 => at.copy_from_slice(&int::<i16>(v)?.to_ne_bytes()),
        FieldType::I32 => at.copy_from_slice(&int::<i32>(v)?.to_ne_bytes()),
        FieldType::I64 => at.copy_from_slice(&int::<i64>(v)?.to_ne_bytes()),
        FieldType::U8 => at.copy_from_slice(&int::<u8>(v)?.to_ne_bytes()),
        FieldType::U16 => at.copy_from_slice(&int::<u16>(v)?.to_ne_bytes()),
        FieldType::U32 => at.copy_from_slice(&int::<u32>(v)?.to_ne_bytes()),
        FieldType::U64 => at.copy_from_slice(&int::<u64>(v)?.to_ne_bytes()),
        // Read like a Rust `Entity`, so a C prefab part's references follow.
        FieldType::Entity => {
            let e: Entity = read_json(v)?;
            at.copy_from_slice(&e.to_bits().to_ne_bytes());
        }
        FieldType::Bool => at[0] = v.as_bool().ok_or_else(|| format!("expected true or false, got {v}"))? as u8,
        FieldType::Vec2 => {
            let xy = v
                .as_array()
                .filter(|a| a.len() == 2)
                .ok_or_else(|| format!("expected [x, y], got {v}"))?;
            for (i, c) in xy.iter().enumerate() {
                at[i * 4..i * 4 + 4].copy_from_slice(&float(c)?.to_ne_bytes());
            }
        }
        FieldType::Color => {
            let Value::Object(rgba) = v else {
                return Err(format!("expected {{\"r\", \"g\", \"b\", \"a\"}}, got {v}"));
            };
            for (i, k) in ["r", "g", "b", "a"].iter().enumerate() {
                // Missing channels keep their current value (zero in new values).
                if let Some(c) = rgba.get(*k) {
                    at[i * 4..i * 4 + 4].copy_from_slice(&float(c)?.to_ne_bytes());
                }
            }
            if let Some(k) = rgba.keys().find(|k| !["r", "g", "b", "a"].contains(&k.as_str())) {
                return Err(format!("colors have r, g, b and a, not `{k}`"));
            }
        }
        FieldType::Text(_) => {
            let text = v.as_str().ok_or_else(|| format!("expected a text, got {v}"))?;
            if text.len() >= at.len() || text.contains('\0') {
                return Err(format!(
                    "{v} doesn't fit: there is room for {} bytes",
                    at.len().saturating_sub(1)
                ));
            }
            at.fill(0);
            at[..text.len()].copy_from_slice(text.as_bytes());
        }
    }
    Ok(())
}

/// Reflection methods on [`World`]: read and write components by name as JSON.
///
/// Comes in with `use ponko::prelude::*;
pub trait WorldReflect {
    /// Makes component `T` visible to reflection under its type name without
    /// the module path (`my_game::Health` becomes `"Health"`), or the name
    /// `#[component(name = "..")]` gives it.
    /// Registering the same type again does nothing.
    ///
    /// **A game rarely needs this**: in the world of a `Game`,
    /// every component without generics that derives `Component`, `Serialize`
    /// and `Deserialize` in a crate that uses `ponko` is reflected already.
    /// Call it in setup for a generic type (`reflect::<Slot<Key>>()`), for
    /// a type from a crate that uses only `ponko_ecs` or implements
    /// `Component` by hand, and in a world made with `World::new()`.
    ///
    /// `Transform2D`, `Sprite`, `Animation` and `Attached` are reflected in
    /// every game by default (a sprite or a sprite-sheet animation with its
    /// texture's file name), and with 3D on,
    /// `Transform3D` and `Model` too (a model with its mesh's file name).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Serialize, Deserialize, Component)]
    /// struct Health { current: f32, max: f32 }
    ///
    /// let mut world = World::new();
    /// world.reflect::<Health>();
    /// let e = world.spawn((Health { current: 3.0, max: 10.0 },));
    /// assert_eq!(world.get_json(e, "Health").unwrap()["current"], 3.0);
    /// ```
    ///
    /// # Panics
    /// If a call reflected a different type under the same name before. (Two
    /// components that reflect themselves under one name are a
    /// [`ReflectError::NameClash`] where the name is used.)
    fn reflect<T: Component + Serialize + DeserializeOwned>(&mut self);

    /// [`reflect`](Self::reflect) under another name, for a type from
    /// another crate that has the same name as one of yours. Also renames a
    /// type that is reflected already. Name your own types with
    /// `#[component(name = "..")]` instead.
    ///
    /// Saves and prefabs hold the name, so keep it the same from one
    /// version of the game to the next.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # mod shop_plugin {
    /// #     #[derive(ponko::prelude::Component, serde::Serialize, serde::Deserialize)] pub struct Door(pub u32);
    /// # }
    /// let mut world = World::new();
    /// world.reflect_as::<shop_plugin::Door>("ShopDoor");
    /// let e = world.spawn((shop_plugin::Door(3),));
    /// assert_eq!(world.get_json(e, "ShopDoor").unwrap(), 3);
    /// ```
    ///
    /// # Panics
    /// As [`reflect`](Self::reflect).
    fn reflect_as<T: Component + Serialize + DeserializeOwned>(&mut self, name: &str);

    /// Makes a component that has no Rust type (one registered with
    /// `RawWorld::register_component`,
    /// such as a C or C++ component) visible
    /// to reflection, by describing its fields. Its JSON is an object with
    /// one entry per field; new values start as zeros, or as
    /// [`reflect_default`](Self::reflect_default) says.
    /// Describing the same component again replaces its fields.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let mut world = World::new();
    /// // A C struct { float current; uint32_t max; }.
    /// // SAFETY: plain bytes, no destructor.
    /// let id = unsafe { world.raw().register_component("Health", 8, 4, None) };
    /// // SAFETY: any values of these fields make a valid Health.
    /// unsafe {
    ///     world.reflect_fields(id, &[
    ///         ponko::reflect::Field::new("current", ponko::reflect::FieldType::F32, 0),
    ///         ponko::reflect::Field::new("max", ponko::reflect::FieldType::U32, 4),
    ///     ]);
    /// }
    /// let e = world.spawn_json(serde_json::json!({ "Health": { "current": 3.5, "max": 10 } })).unwrap();
    /// assert_eq!(world.get_json(e, "Health").unwrap()["max"], 10);
    /// ```
    ///
    /// # Safety
    /// Any bytes where each field holds a value of its type and every other
    /// byte is zero or unchanged must be a valid value of the component.
    ///
    /// # Panics
    /// If the component has a Rust type or a destructor, a field doesn't fit
    /// in it or two fields share a name, or another type is reflected under
    /// the same name.
    unsafe fn reflect_fields(&mut self, id: ComponentId, fields: &[Field]);

    /// Says what a new value of component `id`, described with
    /// [`reflect_fields`](Self::reflect_fields), is: the one at `value`.
    /// The fields a file or a tool leaves out are as in it, and tools reset a
    /// field to it. Says nothing the second time, until the component is
    /// described again. The Rust side of this is `Default`.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let mut world = World::new();
    /// // SAFETY: plain bytes, no destructor; any float is valid; `new` is one.
    /// unsafe {
    ///     let id = world.raw().register_component("Walker", 4, 4, None);
    ///     world.reflect_fields(id, &[ponko::reflect::Field::new("speed", ponko::reflect::FieldType::F32, 0)]);
    ///     let new = 2.5f32;
    ///     world.reflect_default(id, (&raw const new).cast()).unwrap();
    /// }
    /// let e = world.spawn_json(serde_json::json!({ "Walker": {} })).unwrap();
    /// assert_eq!(world.get_json(e, "Walker").unwrap()["speed"], 2.5);
    /// ```
    ///
    /// # Safety
    /// `value` points to a value of the component.
    ///
    /// # Errors
    /// If it isn't described with `reflect_fields`.
    unsafe fn reflect_default(&mut self, id: ComponentId, value: *const u8) -> Result<(), ReflectError>;

    /// Names of all reflected components, in registration order.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// assert_eq!(world.reflected_components(), ["Transform2D"]);
    /// ```
    fn reflected_components(&self) -> Vec<&str>;

    /// Component `name` of entity `e`, as JSON.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    /// let t = world.get_json(e, "Transform2D").unwrap();
    /// assert_eq!(t["position"], serde_json::json!([1.0, 2.0]));
    /// ```
    ///
    /// # Errors
    ///
    /// If `name` isn't reflected, `e` is dead or lacks it, or the value can't be
    /// written as JSON.
    fn get_json(&self, e: Entity, name: &str) -> Result<JsonValue, ReflectError>;

    /// Writes component `name` of entity `e` from JSON, adding the component
    /// if the entity doesn't have it.
    ///
    /// If the entity has it and `value` is an object, only the fields in
    /// `value` change; the rest keep their values. To add a component,
    /// give every field (or the ones the type has `#[serde(default)]` for).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use serde_json::json;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)).rotated(0.5),));
    /// world.set_json(e, "Transform2D", json!({ "position": [5.0, 5.0] })).unwrap();
    /// let t = world.get::<ponko::d2::Transform>(e).unwrap();
    /// assert_eq!((t.position, t.rotation), (vec2(5.0, 5.0), 0.5));
    /// ```
    ///
    /// # Errors
    ///
    /// If `name` isn't reflected, `e` is dead, or `value` doesn't fit the type.
    fn set_json(&mut self, e: Entity, name: &str, value: JsonValue) -> Result<(), ReflectError>;

    /// Removes component `name` from entity `e`. Returns whether it had it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world.spawn((ponko::d2::Transform::default(),));
    /// assert_eq!(world.remove_json(e, "Transform2D"), Ok(true));
    /// assert_eq!(world.remove_json(e, "Transform2D"), Ok(false));
    /// ```
    ///
    /// # Errors
    ///
    /// If `name` isn't reflected or `e` is dead.
    fn remove_json(&mut self, e: Entity, name: &str) -> Result<bool, ReflectError>;

    /// Every reflected component of entity `e`, as one JSON object keyed by
    /// component name. Components that aren't reflected are left out.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world.spawn((ponko::d2::Transform::default(),));
    /// assert!(world.entity_json(e).unwrap().get("Transform2D").is_some());
    /// ```
    ///
    /// # Errors
    ///
    /// If `e` is dead or a component can't be written as JSON.
    fn entity_json(&self, e: Entity) -> Result<JsonValue, ReflectError>;

    /// Spawns an entity from a JSON object keyed by component name, the
    /// format [`entity_json`](Self::entity_json) returns. On error nothing
    /// is left spawned.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use serde_json::json;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world
    ///     .spawn_json(json!({ "Transform2D": { "position": [3.0, 4.0], "rotation": 0.0, "scale": [1.0, 1.0] } }))
    ///     .unwrap();
    /// assert_eq!(world.get::<ponko::d2::Transform>(e).unwrap().position, vec2(3.0, 4.0));
    /// ```
    ///
    /// # Errors
    ///
    /// If a name isn't reflected or a value doesn't fit its type; nothing is
    /// spawned then.
    fn spawn_json(&mut self, components: JsonValue) -> Result<Entity, ReflectError>;

    /// The whole world as JSON: every entity that has reflected components,
    /// with its id, sorted by id. Components that aren't reflected are not
    /// saved; `"not_saved"` counts them by name, and the log names each once
    /// with the reason, so nothing goes missing silently (except those
    /// marked `#[component(no_reflect)]`, which are only counted). Entities with [`NotSaved`] are left out (and not counted). Reflected resources ([`reflect_resource`](Self::reflect_resource))
    /// are saved under `"resources"`; others are not.
    ///
    /// A save holds every reflected value or there is none: one that JSON
    /// can't hold (a map whose keys aren't text or numbers) is an error.
    /// Infinity and NaN, which JSON has no word for, are kept as
    /// `{ "$float": "inf" }`, `"-inf"` and `"nan"`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    /// let save = world.save().unwrap();
    /// assert_eq!(save["entities"].as_array().unwrap().len(), 1);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ReflectError::NotSaveable`] with the component, its entity and the
    /// reason (or the resource) if a value can't be written as JSON.
    fn save(&self) -> Result<JsonValue, ReflectError>;

    /// Replaces every entity with those in `save` (from [`save`](Self::save)),
    /// **with the same ids**, so components that refer to entities stay
    /// valid. Reflected resources in the save are written; all other
    /// resources stay. Everything is checked before anything changes: on
    /// error the world is untouched.
    ///
    /// Old handles may match loaded entities afterwards (the save's ids
    /// take over), which is the point. A value that refers to an entity the
    /// save doesn't hold (one with [`NotSaved`], or despawned before the
    /// save) keeps its id, and no entity spawned later gets that id: it
    /// stays dead.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// let e = world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    /// let save = world.save().unwrap();
    ///
    /// world.get_mut::<ponko::d2::Transform>(e).unwrap().position = vec2(9.0, 9.0);
    /// world.load(&save).unwrap();
    /// assert_eq!(world.get::<ponko::d2::Transform>(e).unwrap().position, vec2(1.0, 2.0));
    /// ```
    ///
    /// # Errors
    ///
    /// If `save` isn't a world save this version reads, names a component or
    /// resource that isn't reflected, or has a value that doesn't fit its
    /// type. Everything is checked first: on an error the world is unchanged.
    ///
    /// The game's [`SaveMigrations`] run on the save first: a save of an
    /// older game version is brought up to date, one of a newer version is
    /// refused ([`ReflectError::NewerSave`]), and a step that fails is
    /// [`ReflectError::Migration`].
    ///
    /// Also if an entity id's index is out of bounds, so that a corrupt or
    /// hostile file can't make the world allocate a huge entity table. Saved
    /// ids are kept, and the world's slot table grows to the highest index,
    /// so indices must be below the largest of: this world's current
    /// [`entity_slots`](World::entity_slots), or 8 × the number of entities in
    /// the save; plus 4,194,304 (2^22) spare slots for the gaps despawns
    /// leave. A world saved by the engine reuses freed slots, so its highest
    /// index is below the most entities it ever had alive at once: its saves
    /// always load in the same session, and in any session unless it once had
    /// over 4 million entities alive and was then saved with less than an
    /// eighth of them.
    fn load(&mut self, save: &JsonValue) -> Result<(), ReflectError>;

    /// Makes resource `R` visible to reflection under its type name without
    /// the module path, like [`reflect`](Self::reflect) does for components.
    /// A resource of yours that derives `Resource`, `Serialize` and
    /// `Deserialize` is by itself in a game; this is for a generic type and
    /// for one from another crate.
    /// Tools (agents through `ponko-mcp`, the control endpoint) can then
    /// read and change it, and world saves include it.
    /// Registering the same type again does nothing.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Serialize, Deserialize)]
    /// struct Score { red: u32, blue: u32 }
    ///
    /// let mut world = World::new();
    /// world.reflect_resource::<Score>();
    /// world.insert_resource(Score { red: 3, blue: 1 });
    /// assert_eq!(world.resource_json("Score").unwrap()["red"], 3);
    /// ```
    ///
    /// # Panics
    /// If a different type with the same short name is already reflected as a resource.
    fn reflect_resource<R: Send + Sync + 'static + Serialize + DeserializeOwned>(&mut self);

    /// Names of the reflected resources, in registration order (whether or
    /// not they're in the world right now).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Score(u32);
    /// let mut world = World::new();
    /// world.reflect_resource::<Score>();
    /// assert_eq!(world.reflected_resources(), ["Score"]);
    /// ```
    fn reflected_resources(&self) -> Vec<&str>;

    /// A reflected resource as JSON.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Score(u32);
    /// let mut world = World::new();
    /// world.reflect_resource::<Score>();
    /// assert_eq!(world.resource_json("Score"), Err(ponko::reflect::ReflectError::MissingResource("Score".into())));
    /// world.insert_resource(Score(7));
    /// assert_eq!(world.resource_json("Score").unwrap(), 7);
    /// ```
    ///
    /// # Errors
    ///
    /// If `name` isn't a reflected resource or isn't in the world.
    fn resource_json(&self, name: &str) -> Result<JsonValue, ReflectError>;

    /// Writes a reflected resource from JSON, inserting it if it's missing.
    /// For a resource that exists, an object changes only the fields it
    /// has, like [`set_json`](Self::set_json).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use serde_json::json;
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Score { red: u32, blue: u32 }
    /// let mut world = World::new();
    /// world.reflect_resource::<Score>();
    /// world.insert_resource(Score { red: 3, blue: 1 });
    /// world.set_resource_json("Score", json!({"blue": 9})).unwrap();
    /// assert_eq!(world.resource::<Score>().blue, 9);
    /// assert_eq!(world.resource::<Score>().red, 3);
    /// ```
    ///
    /// # Errors
    ///
    /// If `name` isn't a reflected resource, or `value` doesn't fit its type.
    fn set_resource_json(&mut self, name: &str, value: JsonValue) -> Result<(), ReflectError>;

    /// Makes resource `name`, one with no Rust type (stored with
    /// [`RawWorld::insert_resource_dynamic`](ponko_ecs::RawWorld::insert_resource_dynamic), the C and C++ path), visible to
    /// reflection by listing its fields, like
    /// [`reflect_fields`](Self::reflect_fields) does for components.
    /// Describing it again replaces the fields.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::alloc::Layout;
    ///
    /// let mut world = World::new();
    /// // A C struct { uint32_t red, blue; }.
    /// let layout = Layout::from_size_align(8, 4).unwrap();
    /// // SAFETY: any values of these fields make a valid Score.
    /// unsafe {
    ///     world.reflect_resource_fields("Score", layout, &[
    ///         ponko::reflect::Field::new("red", ponko::reflect::FieldType::U32, 0),
    ///         ponko::reflect::Field::new("blue", ponko::reflect::FieldType::U32, 4),
    ///     ]);
    /// }
    /// world.set_resource_json("Score", serde_json::json!({ "red": 3, "blue": 1 })).unwrap();
    /// assert_eq!(world.resource_json("Score").unwrap()["red"], 3);
    /// ```
    ///
    /// # Safety
    /// Any bytes where each field holds a value of its type and every other
    /// byte is zero or unchanged must be a valid value of the resource.
    ///
    /// # Panics
    /// If a field doesn't fit, two fields share a name, or a Rust resource
    /// is reflected under the same name.
    unsafe fn reflect_resource_fields(&mut self, name: &str, layout: std::alloc::Layout, fields: &[Field]);

    /// Tells tools the JSON shape of reflected component `name`, where the
    /// type itself can't: one that reads any JSON and sees what fits
    /// (`#[serde(untagged)]`, a `Deserialize` by hand) is opaque to them.
    /// Every other component's shape comes from its type, with the notes of
    /// its `#[field(..)]`, or from
    /// [`reflect_fields`](Self::reflect_fields). What is said here replaces
    /// that, and nothing checks it against the type.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::ValueSchema;
    ///
    /// #[derive(serde::Serialize, serde::Deserialize)]
    /// #[serde(untagged)]
    /// enum Reach { Same(f32), PerSide(Vec2) }
    /// #[derive(Component, serde::Serialize, serde::Deserialize)]
    /// struct Claws { reach: Reach }
    ///
    /// let mut world = World::new();
    /// world.reflect::<Claws>();
    /// let reach = ValueSchema::any_of([ValueSchema::Number, ValueSchema::Vec2]);
    /// world.describe_component("Claws", ValueSchema::object([("reach", reach)])).unwrap();
    /// ```
    ///
    /// # Errors
    /// If no component named `name` is reflected.
    fn describe_component(&mut self, name: &str, schema: ValueSchema) -> Result<(), ReflectError>;

    /// [`describe_component`](Self::describe_component) for a reflected resource.
    ///
    /// # Errors
    /// If no resource named `name` is reflected.
    fn describe_resource(&mut self, name: &str, schema: ValueSchema) -> Result<(), ReflectError>;

    /// Adds `notes` for tools to `field` of reflected component or resource
    /// `name`, as `#[field(..)]` does for a type of yours: for one from
    /// another crate, or from C. An empty `field` is the type itself.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::FieldNotes;
    ///
    /// let mut world = World::new();
    /// world.reflect::<ponko::d2::Transform>();
    /// world.describe_field("Transform2D", "scale", FieldNotes::new().range(0.1..=4.0)).unwrap();
    /// let list = ponko::reflect::component_list(&world);
    /// let scale = &list["components"][0]["schema"]["properties"]["scale"];
    /// assert_eq!(scale["x-ponko-range"], ponko::reflect::json::json!([0.1, 4.0]));
    /// ```
    ///
    /// # Errors
    /// If nothing named `name` is reflected, or it has no such field.
    fn describe_field(&mut self, name: &str, field: &str, notes: FieldNotes) -> Result<(), ReflectError>;
}

/// What tools are told of a reflected type, and where that is from.
fn known_schema(described: Option<&(ValueSchema, SchemaSource)>, form: Option<Form>) -> (ValueSchema, SchemaSource) {
    match (described, form) {
        (Some(described), _) => described.clone(),
        (None, Some(form)) => (form.shape(), SchemaSource::Type),
        (None, None) => (ValueSchema::Opaque, SchemaSource::Fields),
    }
}

/// The JSON Schema of the reflected component `name`; null when nothing
/// describes it.
#[doc(hidden)]
pub fn component_schema(world: &World, name: &str) -> Value {
    let known = registry(world).map(|reg| {
        let form = reg.by_name.get(name).and_then(|&i| reg.list[i].form);
        known_schema(reg.schemas.get(name), form).0
    });
    json_schema(world, known)
}

/// [`component_schema`] of a resource.
#[doc(hidden)]
pub fn resource_schema(world: &World, name: &str) -> Value {
    let known = registry(world).map(|reg| {
        let form = reg.resource_by_name.get(name).and_then(|&i| reg.resources[i].form);
        known_schema(reg.resource_schemas.get(name), form).0
    });
    json_schema(world, known)
}

fn json_schema(world: &World, known: Option<ValueSchema>) -> Value {
    let known = known.filter(|s| *s.shape() != ValueSchema::Opaque);
    known.map_or(Value::Null, |s| name_layers(world, s.to_json_schema()))
}

/// `schema` with the game's collision layers listed wherever it takes one.
#[doc(hidden)]
pub fn name_layers(world: &World, mut schema: Value) -> Value {
    if let Some(layers) = layers(world) {
        crate::schema::fill_in_layers(&mut schema, &layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>());
    }
    schema
}

fn layers(world: &World) -> Option<Vec<parts::Layer>> {
    parts::all().find_map(|part| match part {
        Part::Layers(of) => of(world),
        _ => None,
    })
}

/// The game's collision layers by name, each with those it touches.
fn touching(world: &World) -> Value {
    if let Some(layers) = layers(world) {
        let touches = layers.into_iter().map(|l| (l.name, json!(l.touches)));
        return touches.collect::<serde_json::Map<_, _>>().into();
    }
    json!({})
}

/// Every reflected component and resource with its schema status, for the
/// control endpoint's `capabilities`.
#[doc(hidden)]
pub fn reflected_schemas(world: &World) -> (Vec<Value>, Vec<Value>) {
    let Some(reg) = registry(world) else {
        return (Vec::new(), Vec::new());
    };
    let item = |name: &str, described: Option<&(ValueSchema, SchemaSource)>, form: Option<Form>| {
        let (schema, source) = known_schema(described, form);
        json!({ "name": name, "schema": name_layers(world, schema_json(&schema, source)) })
    };
    let components = reg.list.iter().map(|c| item(&c.name, reg.schemas.get(&c.name), c.form));
    let resources = (reg.resources.iter()).map(|r| item(&r.name, reg.resource_schemas.get(&r.name), r.form));
    (components.collect(), resources.collect())
}

/// Checks `value` against the limits (`#[field(limit = ..)]`) of reflected
/// component `name`, for a tool's edit. `Err` names the field.
#[doc(hidden)]
pub fn check_limits(world: &World, name: &str, value: &Value) -> Result<(), String> {
    let Some(reg) = registry(world) else { return Ok(()) };
    let Some(c) = reg.by_name.get(name).map(|&i| &reg.list[i]) else {
        return Ok(());
    };
    known_schema(reg.schemas.get(name), c.form).0.check_limits(value)
}

/// Checks that reflected component `name` has every field `value` sets, for
/// a tool's edit: reading JSON leaves those it doesn't know out. `Err` names
/// the field and those there are.
#[doc(hidden)]
pub fn check_fields(world: &World, name: &str, value: &Value) -> Result<(), String> {
    component_shape(world, name).map_or(Ok(()), |shape| shape.check_fields(value))
}

/// [`check_fields`] of a resource.
#[doc(hidden)]
pub fn check_resource_fields(world: &World, name: &str, value: &Value) -> Result<(), String> {
    let Some(reg) = registry(world) else { return Ok(()) };
    let Some(r) = reg.resource_by_name.get(name).map(|&i| &reg.resources[i]) else {
        return Ok(());
    };
    known_schema(reg.resource_schemas.get(name), r.form)
        .0
        .check_fields(value)
}

/// What the JSON of reflected component `name` looks like.
#[doc(hidden)]
pub fn component_shape(world: &World, name: &str) -> Option<ValueSchema> {
    let reg = registry(world)?;
    let form = reg.list[*reg.by_name.get(name)?].form;
    Some(known_schema(reg.schemas.get(name), form).0)
}

/// One type as the schema file says it.
#[doc(hidden)]
pub fn schema_item(name: &str, shape: Option<&ValueSchema>, form: Option<Form>) -> Value {
    let shape = shape.cloned().or_else(|| Some(form?.shape()));
    let mut item = json!({ "name": name, "schema": null, "default": form.and_then(Form::default) });
    if let Some(shape) = shape.filter(|s| *s.shape() != ValueSchema::Opaque) {
        item["schema"] = shape.to_json_schema();
    }
    if let Some(source) = form.and_then(Form::source) {
        item["source"] = source;
    }
    item
}

/// The engine's components that only a Cargo feature brings, per feature.
const FEATURE_COMPONENTS: [(&str, &[&str]); 4] = [
    ("navmesh", &["NavAgent3D", "NavArea", "NavLink", "NavObstacle3D"]),
    (
        "physics",
        &["Character2D", "Collider", "Joint2D", "RigidBody", "Surface", "Velocity"],
    ),
    (
        "physics3d",
        &[
            "Buoyancy",
            "Character3D",
            "Collider3D",
            "ColliderFocus",
            "ContactModifier3D",
            "HitZones",
            "Car",
            "WheelModel",
            "Joint3D",
            "RigidBody3D",
            "SquareColliderFocus",
            "Surface",
            "TerrainCollider",
            "Vehicle3D",
            "Velocity3D",
        ],
    ),
    (
        "3d",
        &[
            "AttachToJoint",
            "Attached3D",
            "AudioSource3D",
            "BlockMap",
            "CharacterAnimator",
            "Decal3D",
            "Grass",
            "HeldItem",
            "HeldLayers",
            "LodFadeTime",
            "LodGroup",
            "LodHysteresis",
            "Model",
            "ModelMaterial",
            "ModelMaterials",
            "ParticleEmitter3D",
            "PointLight3D",
            "ReceivesDecals",
            "ReflectionProbe3D",
            "ReflectionRefresh3D",
            "ShadowMesh",
            "PushesGrass",
            "ScatterFile",
            "ShadowOnly",
            "SkinOf",
            "SpotLight3D",
            "TerrainFile",
            "Text3D",
            "Transform3D",
            "Unbaked",
            "Water",
        ],
    ),
];

/// The Cargo feature of ponko that has the engine's component `name`;
/// `None` for a component every build has, and for one of a game.
///
/// ```
/// use ponko::reflect::feature_of;
/// assert_eq!(feature_of("Collider"), Some("physics"));
/// assert_eq!(feature_of("Sprite"), None);
/// ```
#[must_use]
pub fn feature_of(name: &str) -> Option<&'static str> {
    let of = FEATURE_COMPONENTS.iter().find(|(_, names)| names.contains(&name));
    of.map(|(feature, _)| *feature)
}

/// Every component and resource reflected in `world`, for a tool that edits
/// saved scenes without the game's code: an object with `"components"` and
/// `"resources"`, each a list of `{ "name", "schema", "default", "source" }`,
/// and `"files"`, the engine's own kinds of files by their `"format"`.
///
/// `schema` is the type's JSON Schema with its help, ranges and units (the
/// [guide](https://ponko.dev/guide/reflection.html#what-tools-know-of-a-field)
/// has every key), or `null` when only its code knows its shape. `default` is
/// its `Default` as JSON, else what it is when it is read from `{}`, or `null`
/// if it has neither. `source` says which package, file and line it is from;
/// a release build leaves the file out.
///
/// `Ctx::write_schema` writes this and the
/// game's events to a file, as `ponko schema` does. A game run for that
/// (`PONKO_COMPONENTS=<file>`) whose setup fails, as with a level that can't
/// be loaded, writes all but what the setup registers.
///
/// ```
/// use ponko::prelude::*;
/// /// What it can take.
/// #[derive(Component, serde::Serialize, serde::Deserialize)]
/// #[serde(default)]
/// struct Health {
///     #[field(limit = 0.0..)]
///     points: f32,
/// }
/// impl Default for Health {
///     fn default() -> Self { Self { points: 100.0 } }
/// }
///
/// let mut world = World::new();
/// world.reflect::<Health>();
/// let list = ponko::reflect::component_list(&world);
/// let health = &list["components"][0];
/// assert_eq!(health["name"], "Health");
/// assert_eq!(health["default"]["points"], 100.0);
/// assert_eq!(health["schema"]["properties"]["points"]["minimum"], 0.0);
/// ```
#[must_use]
pub fn component_list(world: &World) -> Value {
    let (mut components, mut resources) = (Vec::new(), Vec::new());
    if let Some(reg) = registry(world) {
        let raw: HashMap<&str, &Arc<FieldLayout>> = reg
            .layouts
            .values()
            .map(|layout| (layout.component.as_str(), layout))
            .collect();
        components.extend(reg.list.iter().map(|c| {
            let mut item = schema_item(&c.name, reg.schemas.get(&c.name).map(|s| &s.0), c.form);
            if let (None, Some(layout)) = (c.form, raw.get(c.type_name.as_str())) {
                item["default"] = layout.default_json();
            }
            item
        }));
        resources.extend(
            (reg.resources.iter())
                .map(|r| schema_item(&r.name, reg.resource_schemas.get(&r.name).map(|s| &s.0), r.form)),
        );
    }
    let mut files: Vec<Value> = (parts::all())
        .filter_map(|part| match part {
            Part::File(item) => Some(item()),
            _ => None,
        })
        .collect();
    files.sort_unstable_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let list = json!({
        "format": "ponko-schema",
        "version": 1,
        "components": components,
        "resources": resources,
        "collision_layers": touching(world),
        "files": files,
    });
    name_layers(world, list)
}

fn find_resource(world: &World, name: &str) -> Result<ReflectedResource, ReflectError> {
    registry(world)
        .and_then(|r| {
            let by_old_name = || r.resource_by_name.get(&name_without_paths(name)?);
            let &i = r.resource_by_name.get(name).or_else(by_old_name)?;
            Some(r.resources[i].clone())
        })
        .ok_or_else(|| {
            let clash = registry(world).and_then(|r| r.resource_clashes.get(name));
            clash.unwrap_or_else(|| ReflectError::UnknownResource(name.to_string()))
        })
}

#[doc(hidden)]
pub fn registry(world: &World) -> Option<&Registry> {
    world.get_resource::<Registry>()
}

fn find(world: &World, name: &str) -> Result<Reflected, ReflectError> {
    if let Some(error) = registry(world).and_then(|reg| derived::clash(reg, name)) {
        return Err(error);
    }
    registry(world)
        .and_then(|r| {
            let by_old_name = || r.by_name.get(&name_without_paths(name)?);
            let &i = r.by_name.get(name).or_else(by_old_name)?;
            Some(r.list[i].clone())
        })
        .ok_or_else(|| ReflectError::UnknownComponent(name.to_string()))
}

/// The message for a file whose `"format"` isn't a world save's: what it
/// is instead when that is known, and the call that reads it.
fn not_a_world_save(file: &Value) -> String {
    let what = match &file["format"] {
        Value::String(f) if f == PREFAB_FORMAT => {
            "it is a prefab: spawn it with `ctx.spawn_prefab` instead".to_string()
        }
        Value::String(f) => format!("its \"format\" is {f:?}"),
        Value::Null => "it has no \"format\" field, so it isn't a file ponko wrote".to_string(),
        other => format!("its \"format\" is {other}"),
    };
    format!(
        "not a world save (expected \"format\": \"{SAVE_FORMAT}\"): {what}. \
         A scene or save slot is written by `save_scene`, `Ctx::save_world` or the editor"
    )
}

/// The message for a save of a layout version this engine doesn't read.
fn unsupported_version(version: &Value) -> String {
    let cause = match version.as_u64() {
        Some(v) if v > SAVE_VERSION => "the save was written by a newer ponko: update the engine, or load a save \
             written by this version"
            .to_string(),
        _ => "the file's \"version\" is missing or damaged: restore it from a backup \
             (`Storage::read_backup` for a save slot)"
            .to_string(),
    };
    format!("unsupported save version {version} (this engine reads {SAVE_VERSION}): {cause}")
}

/// `error` from loading `save` into `world` as an [`Error`](crate::error::Error),
/// told where in the file it happened: the first entity that names a
/// component the game didn't register (with the closest registered names),
/// or whose value doesn't fit its type.
#[doc(hidden)]
pub fn locate_load_error(world: &World, save: &Value, error: ReflectError) -> crate::error::Error {
    let entities = save["entities"].as_array().map_or(&[][..], Vec::as_slice);
    let first = |matches: &dyn Fn(&str, &Value) -> bool| {
        entities.iter().find_map(|item| {
            let components = item["components"].as_object()?;
            let named = components.iter().any(|(n, v)| matches(n, v));
            named.then(|| item["entity"].as_u64()).flatten()
        })
    };
    let mut message = error.to_string();
    match &error {
        ReflectError::UnknownComponent(name) => {
            if let Some(id) = first(&|n, _| n == name) {
                message.push_str(&format!("; entity {id} is the first in the file to name it"));
            }
            if feature_of(name).is_some() {
                return crate::error::Error::new(crate::error::Error::from(error).kind(), message);
            }
            let known = world.reflected_components();
            let close = crate::suggest::suggestions(name, &known);
            if !close.is_empty() {
                let close: Vec<String> = close.iter().map(|c| format!("`{c}`")).collect();
                message.push_str(&format!("; did you mean {}?", close.join(" or ")));
            } else if known.is_empty() {
                message.push_str("; this world has no reflected component");
            } else {
                message.push_str("; `world.reflected_components()` lists the names registered");
            }
        }
        ReflectError::BadValue {
            component,
            message: why,
        } if !component.starts_with('<') => {
            let fits = |n: &str, v: &Value| n == component && find(world, n).is_ok_and(|c| (c.check)(v).is_err());
            if let Some(id) = first(&fits) {
                message = format!("bad value for `{component}` on entity {id}: {why}");
            }
        }
        _ => {}
    }
    crate::error::Error::new(crate::error::Error::from(error).kind(), message)
}

/// [`locate_load_error`] for a failure that isn't about a file's entities (a
/// prefab's component): the hints without the entity.
#[doc(hidden)]
pub fn explain_error(world: &World, error: ReflectError) -> crate::error::Error {
    locate_load_error(world, &Value::Null, error)
}

/// Whether `value` makes a whole component `name`, read without touching the
/// world: the check [`WorldReflect::load`] runs first (mods check their
/// files with it before anything is mounted).
#[doc(hidden)]
pub fn check_component(world: &World, name: &str, value: &Value) -> Result<(), ReflectError> {
    (find(world, name)?.check)(value).map_err(bad_value(name))
}

/// Whether component `name` is reflected in `world`.
#[doc(hidden)]
pub fn is_reflected(world: &World, name: &str) -> Result<(), ReflectError> {
    find(world, name).map(drop)
}

/// Checks a world save (a scene) like [`WorldReflect::load`] does before it
/// changes anything, without loading it: its format, and each entity's
/// components and each resource after the game's migrations. `named_by_link`
/// gives the components that a link to a prefab names.
#[doc(hidden)]
pub fn check_world_save(
    world: &World,
    save: &Value,
    named_by_link: impl Fn(&Value) -> Result<Vec<String>, String>,
) -> Result<(), ReflectError> {
    let bad = |message: String| ReflectError::BadValue {
        component: "<world>".into(),
        message,
    };
    if save["version"].as_u64() != Some(SAVE_VERSION) {
        return Err(bad(unsupported_version(&save["version"])));
    }
    let save = migrate::migrate(world, save)?;
    let list = save["entities"]
        .as_array()
        .ok_or_else(|| bad("missing \"entities\" list".into()))?;
    // A level may call an entity `"12/3"`.
    Entity::with_names(&Default::default(), || {
        for item in list {
            if item.get("prefab").is_some() {
                // A link changes some fields of a prefab: only names are known here.
                for name in named_by_link(item).map_err(bad)? {
                    is_reflected(world, &name)?;
                }
                continue;
            }
            if let Some(Value::Object(components)) = item.get("components") {
                for (name, value) in components {
                    check_component(world, name, value)?;
                }
            }
        }
        if let Some(Value::Object(resources)) = save.get("resources") {
            for (name, value) in resources {
                (find_resource(world, name)?.check)(value).map_err(bad_value(name))?;
            }
        }
        Ok(())
    })
}

/// Gives `e` component `name` with exactly `value`: unlike
/// [`WorldReflect::set_json`], nothing of the value it has is kept.
#[doc(hidden)]
pub fn put_json(world: &mut World, e: Entity, name: &str, value: Value) -> Result<(), ReflectError> {
    let c = find(world, name)?;
    if !world.is_alive(e) {
        return Err(ReflectError::NoSuchEntity(e));
    }
    (c.set)(world, e, value).map_err(bad_value(name))
}

/// `base` as it is after [`WorldReflect::set_json`] of `patch` on a
/// component `name` holding it.
#[doc(hidden)]
pub fn merged(world: &World, name: &str, base: &Value, patch: &Value) -> Result<Value, ReflectError> {
    if !patch.is_object() {
        return Ok(patch.clone());
    }
    let mut out = base.clone();
    merge_value(&mut out, patch.clone(), &find(world, name)?.check);
    Ok(out)
}

/// Whether `value` is a world save (`"format": "ponko-world"`).
#[doc(hidden)]
pub fn is_world_save(value: &Value) -> bool {
    value["format"] == SAVE_FORMAT
}

fn bad_value(component: &str) -> impl FnOnce(String) -> ReflectError + '_ {
    move |message| ReflectError::BadValue {
        component: component.to_string(),
        message,
    }
}

/// The error for a value that can't be written: `entity`'s component, or a
/// resource.
fn not_saveable(entity: Option<Entity>, name: &str) -> impl FnOnce(String) -> ReflectError + '_ {
    move |message| ReflectError::NotSaveable {
        entity,
        name: name.to_owned(),
        message,
    }
}

/// The entities a save holds, in id order, and the components it can't hold
/// with how many entities have them.
#[doc(hidden)]
pub fn entities_to_save(world: &World) -> (Vec<Entity>, HashMap<ComponentId, usize>) {
    let reflected: std::collections::HashSet<&str> = registry(world).map_or_else(Default::default, |r| {
        r.list.iter().map(|c| c.type_name.as_str()).collect()
    });
    let mut left: HashMap<ComponentId, usize> = HashMap::new();
    let mut entities: Vec<Entity> = Vec::new();
    let left_out = world.component_id::<NotSaved>();
    // Those that another component of the entity makes again, with that one.
    let made_again: Vec<(ComponentId, ComponentId)> = parts::all()
        .filter_map(|part| match part {
            Part::MadeAgain { component, by } => component(world).zip(by(world)),
            _ => None,
        })
        .collect();
    for a in world
        .raw_ref()
        .archetypes()
        .iter()
        .filter(|a| a.entities().first().is_some_and(|e| !e.is_derived()))
        .filter(|a| left_out.is_none_or(|id| !a.component_ids().contains(&id)))
    {
        for &id in a.component_ids() {
            if made_again
                .iter()
                .any(|(made, by)| *made == id && a.component_ids().contains(by))
            {
                continue;
            }
            if !reflected.contains(world.component_info(id).name()) {
                *left.entry(id).or_default() += a.len();
            }
        }
        entities.extend_from_slice(a.entities());
    }
    entities.sort_unstable_by_key(|e| e.to_bits());
    (entities, left)
}

/// Says, once per component, what a save left out ([`entities_to_save`]).
#[doc(hidden)]
pub fn report_not_saved(world: &World, left: HashMap<ComponentId, usize>) {
    if !left.is_empty() {
        derived::report_not_saved(world, &left.into_iter().collect::<Vec<_>>());
    }
}

/// [`WorldReflect::save`] of `world`'s entities, with its reflected
/// resources (`resources`, from [`resources_to_save`]) and game version given:
/// a [`WorldCapture`] makes those at the capture, from the world it copied,
/// and the entities later, from its copy.
///
/// # Errors
///
/// [`ReflectError::NotSaveable`] for a component that can't be written (of
/// the first entity, by id, that has one, on any number of threads).
pub(crate) fn save_of(
    world: &World,
    resources: serde_json::Map<String, Value>,
    game_version: Option<u32>,
    on: SaveOn,
) -> Result<JsonValue, ReflectError> {
    let (entities, left) = entities_to_save(world);
    let mut not_saved: std::collections::BTreeMap<String, usize> = Default::default();
    for (&id, count) in &left {
        *not_saved.entry(name_of(world, id)).or_default() += count;
    }
    // Each entity's JSON on its own. The text is the same on any number of
    // threads.
    // In a frame, moving bodies are held where they're drawn: a save has the
    // pose of the last step.
    let stepped: Vec<(&str, parts::SteppedAt)> = stepped().map(|s| (s.component, (s.at)(world))).collect();
    // The first refusal by entity id, whichever thread meets it.
    let refused: Mutex<Option<(u64, ReflectError)>> = Mutex::new(None);
    let one = |&e: &Entity| match world.entity_json(e) {
        Ok(Value::Object(mut components)) if !components.is_empty() => {
            for (name, at) in &stepped {
                if let Some(saved) = components.get_mut(*name)
                    && let Some(at) = at(e)
                {
                    *saved = at;
                }
            }
            Some(serde_json::json!({ "entity": e.to_bits(), "components": components }))
        }
        Ok(_) => None,
        Err(error) => {
            let mut first = refused.lock().unwrap_or_else(PoisonError::into_inner);
            if first.as_ref().is_none_or(|(id, _)| e.to_bits() < *id) {
                *first = Some((e.to_bits(), error));
            }
            None
        }
    };
    // On the frame pool, as parallel queries run, where the threads
    // allocate without waiting for each other (see `SAVE_SHARED`).
    let entities: Vec<Value> = if on == SaveOn::OwnThreads {
        on_own_threads(&entities, one)
    } else if crate::frame_pool::share(|| SAVE_SHARED) {
        crate::frame_pool::run(|| {
            crate::profile_scope!("reflect/shared_save");
            entities.par_iter().filter_map(one).collect()
        })
    } else {
        crate::profile_scope!("reflect/save");
        entities.iter().filter_map(one).collect()
    };
    if let Some((_, error)) = refused.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(error);
    }
    report_not_saved(world, left);
    let mut save = serde_json::json!({
        "format": SAVE_FORMAT,
        "version": SAVE_VERSION,
        "entities": entities,
        "resources": resources,
        "not_saved": not_saved,
    });
    if let Some(version) = game_version {
        save[migrate::GAME_VERSION] = version.into();
    }
    Ok(save)
}

fn stepped() -> impl Iterator<Item = &'static parts::Stepped> {
    parts::all().filter_map(|part| match part {
        Part::Stepped(s) => Some(s),
        _ => None,
    })
}

/// Where [`save_of`] turns entities into JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveOn {
    /// The frame pool, as parallel queries run: a save on the game thread.
    FramePool,
    /// The calling thread and scoped threads of its own: a save made off
    /// the game thread, in a `Job`. Rayon there
    /// would let a thread that waits for its part of the save steal another
    /// job, one that may wait for this save to be written (background saves
    /// are written in order): a deadlock.
    OwnThreads,
}

/// Entities at least each extra thread of [`on_own_threads`] takes.
const ENTITIES_PER_THREAD: usize = 8192;

/// `entities.iter().filter_map(one)`, in order, cut into pieces for up to
/// half the cores (the job pool's share): the first piece on this thread,
/// the others on scoped threads. On the web, all of it on this thread.
fn on_own_threads(entities: &[Entity], one: impl Fn(&Entity) -> Option<Value> + Sync) -> Vec<Value> {
    let cores = if cfg!(target_arch = "wasm32") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
    };
    let pieces = (cores / 2).clamp(1, (entities.len() / ENTITIES_PER_THREAD).max(1));
    if pieces == 1 {
        return entities.iter().filter_map(one).collect();
    }
    let size = entities.len().div_ceil(pieces);
    let one = &one;
    std::thread::scope(|s| {
        let rest: Vec<_> = entities
            .chunks(size)
            .skip(1)
            .map(|piece| {
                let work = move || piece.iter().filter_map(one).collect::<Vec<Value>>();
                // A thread that can't start: its piece is made here, below.
                std::thread::Builder::new()
                    .name("ponko-save".into())
                    .spawn_scoped(s, work)
                    .map_err(|_| piece)
            })
            .collect();
        let mut out: Vec<Value> = entities[..size].iter().filter_map(one).collect();
        for piece in rest {
            match piece {
                Ok(thread) => out.extend(thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))),
                Err(piece) => out.extend(piece.iter().filter_map(one)),
            }
        }
        out
    })
}

/// The resources a save of `world` holds, and a word on those of the game
/// that it doesn't.
pub(crate) fn resources_to_save(world: &World) -> Result<serde_json::Map<String, Value>, ReflectError> {
    derived::resources::report_not_saved(world);
    let mut resources = resources_json(world)?;
    resources.retain(|name, _| is_saved_resource(world, name));
    Ok(resources)
}

/// Whether saves have reflected resource `name`: `#[resource(no_save)]` says
/// that they don't.
#[doc(hidden)]
#[must_use]
pub fn is_saved_resource(world: &World, name: &str) -> bool {
    registry(world).is_none_or(|reg| {
        let resource = reg.resource_by_name.get(name).map(|&i| &reg.resources[i]);
        resource.is_none_or(|r| !reg.not_saved.contains(&r.type_name))
    })
}

/// `world`'s reflected resources as JSON, by name, also those that saves
/// don't have.
///
/// # Errors
///
/// [`ReflectError::NotSaveable`] for the first that can't be written.
#[doc(hidden)]
pub fn resources_json(world: &World) -> Result<serde_json::Map<String, Value>, ReflectError> {
    let mut resources = serde_json::Map::new();
    for r in registry(world).map_or(&[][..], |r| &r.resources) {
        if let Some(value) = (r.get)(world) {
            let value = value.map_err(not_saveable(None, &r.name))?;
            resources.insert(r.name.clone(), value);
        }
    }
    Ok(resources)
}

impl WorldReflect for World {
    #[track_caller]
    fn reflect<T: Component + Serialize + DeserializeOwned>(&mut self) {
        add::<T>(self, None, Source::Call);
    }

    #[track_caller]
    fn reflect_as<T: Component + Serialize + DeserializeOwned>(&mut self, name: &str) {
        add::<T>(self, Some(name), Source::Call);
    }

    unsafe fn reflect_default(&mut self, id: ComponentId, value: *const u8) -> Result<(), ReflectError> {
        let Some(layout) = registry(self).and_then(|reg| reg.layouts.get(&id)) else {
            return Err(ReflectError::UnknownComponent(
                self.component_info(id).name().to_string(),
            ));
        };
        // SAFETY: the caller points to a value of the component, `size` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(value, layout.size) };
        let _ = layout.default.set(bytes.to_vec());
        Ok(())
    }

    #[track_caller]
    unsafe fn reflect_fields(&mut self, id: ComponentId, fields: &[Field]) {
        let info = self.component_info(id);
        let name = info.name().to_string();
        let size = info.layout().size();
        assert!(
            info.type_id().is_none() && !info.needs_drop(),
            "World::reflect_fields: `{name}` is a Rust type or has a destructor; use `reflect::<T>()`"
        );
        let layout = Arc::new(FieldLayout::new(&name, size, fields));
        if self.get_resource::<Registry>().is_none() {
            self.insert_resource(Registry::default());
        }
        let reg = self.resource_mut::<Registry>();
        reg.layouts.insert(id, layout.clone());
        reg.schemas
            .insert(name.clone(), (ValueSchema::from_fields(fields), SchemaSource::Fields));
        let entry = |name: &str| {
            let (l, g, k, st) = (layout.clone(), layout.clone(), layout.clone(), layout.clone());
            let sa = layout.clone();
            Reflected {
                name: name.to_string(),
                type_name: name.to_string(),
                get: Arc::new(move |w: &World, e| {
                    // SAFETY: the pointer is to a live value of `id`, `size` bytes.
                    w.raw_ref().get_dynamic(e, id).map(|p| Ok(unsafe { g.read(p) }))
                }),
                set: Arc::new(move |w: &mut World, e, v| {
                    let bytes = l.bytes(w.raw_ref().get_dynamic(e, id), &v)?;
                    // SAFETY: `reflect_fields`' caller promised these bytes are a valid value.
                    unsafe { w.raw().insert_dynamic(e, id, bytes.as_ptr()) };
                    Ok(())
                }),
                spawn: Arc::new(move |w: &mut World, v| {
                    let bytes = st.bytes(None, &v)?;
                    // SAFETY: as above.
                    Ok(unsafe { w.raw().spawn_dynamic(&[(id, bytes.as_ptr())]) })
                }),
                spawn_at: Arc::new(move |w: &mut World, e, v| {
                    let bytes = sa.bytes(None, &v)?;
                    // SAFETY: as above.
                    Ok(unsafe { w.raw().spawn_at_dynamic(e, &[(id, bytes.as_ptr())]) })
                }),
                check: Arc::new(move |v: &Value| k.bytes(None, v).map(drop)),
                remove: Arc::new(move |w: &mut World, e| w.raw().remove_dynamic(e, id)),
                register: |_| {},
                form: None,
            }
        };
        match reg.by_name.get(&name) {
            // Describing the same component again replaces its fields.
            Some(&i) if reg.list[i].type_name == name => reg.list[i] = entry(&name),
            Some(&i) => panic!(
                "World::reflect_fields: `{name}` is already reflected as `{}`; use a unique name or its original schema",
                reg.list[i].type_name
            ),
            None => reg.add(entry(&name)),
        }
    }

    fn reflected_components(&self) -> Vec<&str> {
        registry(self).map_or_else(Vec::new, |r| {
            let named = |c: &&Reflected| !r.clashes.contains_key(&c.name);
            r.list.iter().filter(named).map(|c| c.name.as_str()).collect()
        })
    }

    fn get_json(&self, e: Entity, name: &str) -> Result<JsonValue, ReflectError> {
        let c = find(self, name)?;
        if !self.is_alive(e) {
            return Err(ReflectError::NoSuchEntity(e));
        }
        match (c.get)(self, e) {
            Some(v) => v.map_err(not_saveable(Some(e), name)),
            None if has_component(self, e, &c.type_name) => Err(ReflectError::MadeInCode {
                entity: e,
                component: name.to_string(),
            }),
            None => Err(ReflectError::MissingComponent {
                entity: e,
                component: name.to_string(),
            }),
        }
    }

    fn set_json(&mut self, e: Entity, name: &str, value: JsonValue) -> Result<(), ReflectError> {
        let c = find(self, name)?;
        if !self.is_alive(e) {
            return Err(ReflectError::NoSuchEntity(e));
        }
        let value = match (c.get)(self, e) {
            Some(current) if value.is_object() => {
                let mut current = current.map_err(not_saveable(Some(e), name))?;
                merge_value(&mut current, value, &c.check);
                current
            }
            _ => value,
        };
        (c.set)(self, e, value).map_err(bad_value(name))
    }

    fn remove_json(&mut self, e: Entity, name: &str) -> Result<bool, ReflectError> {
        let c = find(self, name)?;
        if !self.is_alive(e) {
            return Err(ReflectError::NoSuchEntity(e));
        }
        Ok((c.remove)(self, e))
    }

    fn entity_json(&self, e: Entity) -> Result<JsonValue, ReflectError> {
        if !self.is_alive(e) {
            return Err(ReflectError::NoSuchEntity(e));
        }
        let mut out = serde_json::Map::new();
        let Some(reg) = registry(self) else {
            return Ok(Value::Object(out));
        };
        for c in &reg.list {
            if let Some(v) = (c.get)(self, e) {
                if let Some(error) = derived::clash(reg, &c.name) {
                    return Err(error);
                }
                out.insert(c.name.clone(), v.map_err(not_saveable(Some(e), &c.name))?);
            }
        }
        Ok(Value::Object(out))
    }

    fn spawn_json(&mut self, components: JsonValue) -> Result<Entity, ReflectError> {
        let Value::Object(map) = components else {
            return Err(ReflectError::BadValue {
                component: "<entity>".into(),
                message: "expected an object keyed by component name".into(),
            });
        };
        // Look every name up first, so an unknown name spawns nothing.
        let parts = map
            .into_iter()
            .map(|(name, v)| find(self, &name).map(|c| (c, v)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut parts = parts.into_iter();
        let Some((first, value)) = parts.next() else {
            return Err(ReflectError::BadValue {
                component: "<entity>".into(),
                message: "an entity needs at least one component".into(),
            });
        };
        let e = (first.spawn)(self, value).map_err(bad_value(&first.name))?;
        for (c, value) in parts {
            if let Err(message) = (c.set)(self, e, value) {
                self.despawn(e);
                return Err(ReflectError::BadValue {
                    component: c.name,
                    message,
                });
            }
        }
        Ok(e)
    }

    #[track_caller]
    fn reflect_resource<R: Send + Sync + 'static + Serialize + DeserializeOwned>(&mut self) {
        add_resource::<R>(self, None, Source::Call);
    }

    fn reflected_resources(&self) -> Vec<&str> {
        registry(self).map_or_else(Vec::new, |r| r.resources.iter().map(|c| c.name.as_str()).collect())
    }

    fn resource_json(&self, name: &str) -> Result<JsonValue, ReflectError> {
        let r = find_resource(self, name)?;
        match (r.get)(self) {
            Some(v) => v.map_err(not_saveable(None, name)),
            None => Err(ReflectError::MissingResource(name.to_string())),
        }
    }

    fn set_resource_json(&mut self, name: &str, value: JsonValue) -> Result<(), ReflectError> {
        let r = find_resource(self, name)?;
        let value = match (r.get)(self) {
            Some(current) if value.is_object() => {
                let mut current = current.map_err(not_saveable(None, name))?;
                merge_value(&mut current, value, &r.check);
                current
            }
            _ => value,
        };
        (r.set)(self, value).map_err(bad_value(name))
    }

    #[track_caller]
    unsafe fn reflect_resource_fields(&mut self, name: &str, layout: std::alloc::Layout, fields: &[Field]) {
        let schema = ValueSchema::from_fields(fields);
        let fields = Arc::new(FieldLayout::new(name, layout.size(), fields));
        if self.get_resource::<Registry>().is_none() {
            self.insert_resource(Registry::default());
        }
        let (read, write, check) = (fields.clone(), fields.clone(), fields);
        let (get_name, set_name) = (name.to_string(), name.to_string());
        let entry = ReflectedResource {
            name: name.to_string(),
            type_name: name.to_string(),
            get: Arc::new(move |w: &World| {
                // SAFETY: the pointer is to the live resource, `layout.size()` bytes.
                w.raw_ref()
                    .get_resource_dynamic(&get_name)
                    .map(|p| Ok(unsafe { read.read(p) }))
            }),
            set: Arc::new(move |w: &mut World, v| {
                let bytes = write.bytes(w.raw_ref().get_resource_dynamic(&set_name), &v)?;
                // SAFETY: `bytes` holds `layout.size()` bytes, a valid value as
                // `reflect_resource_fields`' caller promised.
                unsafe { w.raw().insert_resource_dynamic(&set_name, layout, bytes.as_ptr()) };
                Ok(())
            }),
            check: Arc::new(move |v: &Value| check.bytes(None, v).map(drop)),
            form: None,
        };
        let reg = self.resource_mut::<Registry>();
        match reg.resource_by_name.get(name) {
            Some(&i) if reg.resources[i].type_name == name => reg.resources[i] = entry,
            Some(&i) => panic!(
                "World::reflect_resource_fields: `{name}` is already reflected as `{}`; use a unique name or its original schema",
                reg.resources[i].type_name
            ),
            None => {
                reg.resource_by_name.insert(name.to_string(), reg.resources.len());
                reg.resources.push(entry);
            }
        }
        reg.resource_schemas
            .insert(name.to_string(), (schema, SchemaSource::Fields));
    }

    fn describe_component(&mut self, name: &str, schema: ValueSchema) -> Result<(), ReflectError> {
        let reg = self
            .get_resource_mut::<Registry>()
            .filter(|r| r.by_name.contains_key(name))
            .ok_or_else(|| ReflectError::UnknownComponent(name.to_string()))?;
        reg.schemas.insert(name.to_string(), (schema, SchemaSource::Described));
        Ok(())
    }

    fn describe_resource(&mut self, name: &str, schema: ValueSchema) -> Result<(), ReflectError> {
        let reg = self
            .get_resource_mut::<Registry>()
            .filter(|r| r.resource_by_name.contains_key(name))
            .ok_or_else(|| ReflectError::UnknownResource(name.to_string()))?;
        reg.resource_schemas
            .insert(name.to_string(), (schema, SchemaSource::Described));
        Ok(())
    }

    fn describe_field(&mut self, name: &str, field: &str, notes: FieldNotes) -> Result<(), ReflectError> {
        let unknown = || ReflectError::UnknownComponent(name.to_string());
        let reg = self.get_resource_mut::<Registry>().ok_or_else(unknown)?;
        let (schemas, form) = match (reg.by_name.get(name), reg.resource_by_name.get(name)) {
            (Some(&i), _) => (&mut reg.schemas, reg.list[i].form),
            (None, Some(&i)) => (&mut reg.resource_schemas, reg.resources[i].form),
            (None, None) => return Err(unknown()),
        };
        let (mut schema, source) = known_schema(schemas.get(name), form);
        if field.is_empty() {
            schema = schema.with(notes);
        } else if !schema.note_field(field, notes) {
            return Err(ReflectError::BadValue {
                component: name.to_string(),
                message: format!("it has no field `{field}`"),
            });
        }
        schemas.insert(name.to_string(), (schema, source));
        Ok(())
    }

    fn save(&self) -> Result<JsonValue, ReflectError> {
        save_of(
            self,
            resources_to_save(self)?,
            migrate::game_version(self),
            SaveOn::FramePool,
        )
    }

    fn load(&mut self, save: &JsonValue) -> Result<(), ReflectError> {
        let bad = |message: String| ReflectError::BadValue {
            component: "<save>".into(),
            message,
        };
        if save["format"] != SAVE_FORMAT {
            return Err(bad(not_a_world_save(save)));
        }
        if save["version"].as_u64() != Some(SAVE_VERSION) {
            return Err(bad(unsupported_version(&save["version"])));
        }
        // The game's own changes: older saves are brought up to date first.
        let save = migrate::migrate(self, save)?;
        let list = save["entities"]
            .as_array()
            .ok_or_else(|| bad("missing \"entities\" list".into()))?;

        // Check everything first, so a bad save leaves the world as it was.
        let mut plan = Vec::with_capacity(list.len());
        let mut seen = std::collections::HashSet::with_capacity(list.len());
        // The entities the values refer to.
        let mut named = Vec::new();
        let mut highest: Option<u64> = None;
        for item in list {
            let id = item["entity"]
                .as_u64()
                .ok_or_else(|| bad(format!("entity id missing or not a number: {}", item["entity"])))?;
            if !seen.insert(id) || Entity::from_bits(id).index() == u32::MAX {
                return Err(bad(format!("entity id {id} appears twice or is invalid")));
            }
            if let Some(prefab) = item.get("prefab") {
                return Err(bad(format!(
                    "entity {id} is a link to prefab {prefab}, so this is a level: load it with `ctx.load_scene`"
                )));
            }
            let Some(Value::Object(components)) = item.get("components") else {
                return Err(bad(format!("entity {id} has no \"components\" object")));
            };
            if components.is_empty() {
                return Err(bad(format!("entity {id} has no components")));
            }
            let mut parts = Vec::with_capacity(components.len());
            for (name, value) in components {
                let c = find(self, name)?;
                let (fits, read) = Entity::recording(|| (c.check)(value));
                fits.map_err(bad_value(name))?;
                named.extend(read);
                parts.push((c, value.clone()));
            }
            plan.push((Entity::from_bits(id), parts));
            if highest.is_none_or(|h| Entity::from_bits(h).index() < Entity::from_bits(id).index()) {
                highest = Some(id);
            }
        }
        // Bound the slot table the ids would grow (see the docs of `load`).
        let allowed = self
            .entity_slots()
            .max(list.len().saturating_mul(LOAD_SLOTS_PER_ENTITY))
            .saturating_add(LOAD_SPARE_SLOTS);
        if let Some(id) = highest
            && Entity::from_bits(id).index() as usize >= allowed
        {
            return Err(bad(format!(
                "entity id {id} has index {}, but a save of {} entities may only use indices below {allowed}; \
                 the file is corrupt or not a world save",
                Entity::from_bits(id).index(),
                list.len()
            )));
        }
        // Saves from before resources were saved have none.
        let mut resource_plan = Vec::new();
        if let Some(saved) = save.get("resources") {
            let saved = saved
                .as_object()
                .ok_or_else(|| bad("\"resources\" is not an object".into()))?;
            for (name, value) in saved {
                let r = find_resource(self, name)?;
                let (fits, read) = Entity::recording(|| (r.check)(value));
                fits.map_err(bad_value(name))?;
                named.extend(read);
                resource_plan.push((r, value.clone()));
            }
        }
        named.retain(|e| !seen.contains(&e.to_bits()) && e.index() != u32::MAX);
        let (gone, never) = unsaved_references(named, &plan, allowed);

        self.reset();
        for e in gone {
            self.retire_id(e);
        }
        // Counted as soon as the old entities are gone, so linked services
        // never keep them.
        let loads = world_loads(self) + 1;
        self.insert_resource(WorldLoads(loads));
        for s in stepped() {
            (s.forget)(self);
        }
        let apply = || {
            for (e, parts) in plan {
                let mut parts = parts.into_iter();
                let (first, value) = parts.next().expect("checked: at least one component");
                let placed = (first.spawn_at)(self, e, value).map_err(bad_value(&first.name))?;
                debug_assert!(placed, "ids are unique and the world was reset");
                for (c, value) in parts {
                    (c.set)(self, e, value).map_err(bad_value(&c.name))?;
                }
            }
            for (r, value) in resource_plan {
                (r.set)(self, value).map_err(bad_value(&r.name))?;
            }
            Ok(())
        };
        if never.is_empty() {
            apply()
        } else {
            Entity::with_remap(&never, apply)
        }
    }
}

/// What to do about `named`, the ids a save refers to but doesn't hold, so
/// that none is ever given to an entity spawned after the load: those to
/// mark as despawned, in order, and those to read as an id no entity can
/// have. The second are only in damaged files: past the slots a load may
/// use, or newer than the saved entity in their slot.
fn unsaved_references<T>(
    mut named: Vec<Entity>,
    saved: &[(Entity, T)],
    slots: usize,
) -> (Vec<Entity>, HashMap<Entity, Entity>) {
    let mut never = HashMap::new();
    if named.is_empty() {
        return (named, never);
    }
    named.sort_unstable_by_key(|e| e.to_bits());
    named.dedup();
    let held: HashMap<u32, u64> = saved.iter().map(|(e, _)| (e.index(), e.to_bits())).collect();
    named.retain(|&e| match held.get(&e.index()) {
        Some(&bits) if e.to_bits() < bits => false, // its slot moved on: it stays dead
        None if (e.index() as usize) < slots => true,
        _ => {
            never.insert(e, Entity::NOBODY);
            false
        }
    });
    (named, never)
}

/// Takes the references to entities that aren't `inside` out of an entity's
/// JSON `components`: they name [`Entity::NOBODY`] afterwards. Gives those
/// that named a living entity, as (component, field, entity); the field is a
/// path such as `targets[0]`, empty for a component that is one entity.
#[doc(hidden)]
pub fn drop_outside_references(
    world: &World,
    components: &mut Value,
    inside: &std::collections::HashSet<Entity>,
) -> Vec<(String, String, Entity)> {
    let mut dropped = Vec::new();
    let (Some(reg), Value::Object(components)) = (registry(world), components) else {
        return dropped;
    };
    for (name, value) in components {
        let Some(&i) = reg.by_name.get(name) else { continue };
        let read = |value: &Value| {
            let (_, read) = Entity::recording(|| (reg.list[i].check)(value));
            read.into_iter()
                .filter(|e| *e != Entity::NOBODY && !inside.contains(e))
                .collect::<Vec<_>>()
        };
        let mut left = read(value);
        if left.is_empty() {
            continue;
        }
        // Only the type knows which numbers are entities: each number that
        // could be one is changed, and stays changed if the type then reads
        // one outside entity fewer.
        let mut paths = Vec::new();
        numbers(value, &mut String::new(), &mut paths);
        for path in paths {
            let Some(at) = value.pointer_mut(&path) else { continue };
            let Some(e) = at.as_u64().map(Entity::from_bits).filter(|e| left.contains(e)) else {
                continue;
            };
            let before = std::mem::replace(at, Value::from(Entity::NOBODY.to_bits()));
            let now = read(value);
            if now.len() < left.len() {
                left = now;
                if world.is_alive(e) {
                    dropped.push((name.clone(), field_of(&path), e));
                }
            } else if let Some(at) = value.pointer_mut(&path) {
                *at = before;
            }
        }
    }
    dropped
}

/// The JSON pointers of every number in `value`, which is at `path`.
fn numbers(value: &Value, path: &mut String, out: &mut Vec<String>) {
    let len = path.len();
    match value {
        Value::Number(_) => out.push(path.clone()),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                path.push_str(&format!("/{i}"));
                numbers(item, path, out);
                path.truncate(len);
            }
        }
        Value::Object(fields) => {
            for (key, item) in fields {
                path.push('/');
                path.push_str(&key.replace('~', "~0").replace('/', "~1"));
                numbers(item, path, out);
                path.truncate(len);
            }
        }
        _ => {}
    }
}

/// A JSON pointer as a field is written in code: `/targets/0` is `targets[0]`.
fn field_of(pointer: &str) -> String {
    let mut field = String::new();
    for part in pointer.split('/').skip(1) {
        if part.bytes().all(|b| b.is_ascii_digit()) {
            field.push_str(&format!("[{part}]"));
        } else {
            if !field.is_empty() {
                field.push('.');
            }
            field.push_str(&part.replace("~1", "/").replace("~0", "~"));
        }
    }
    field
}

/// Whether `e` has the component with this full type name, whatever its
/// reflected getter says of it.
fn has_component(world: &World, e: Entity, type_name: &str) -> bool {
    let world = world.raw_ref();
    world
        .component_by_name(type_name)
        .is_some_and(|id| world.get_dynamic(e, id).is_some())
}

/// Every name under `key` at any depth inside the `components` anywhere in
/// `json`.
#[doc(hidden)]
pub fn names_within(json: &Value, components: &[&str], key: &str, out: &mut Vec<String>) {
    fn names(json: &Value, key: &str, out: &mut Vec<String>) {
        match json {
            Value::Object(map) => {
                for (k, value) in map {
                    match value {
                        Value::String(name) if k == key => out.push(name.clone()),
                        _ => names(value, key, out),
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|v| names(v, key, out)),
            _ => {}
        }
    }
    match json {
        Value::Object(map) => {
            for (k, value) in map {
                if components.contains(&k.as_str()) {
                    names(value, key, out);
                } else {
                    names_within(value, components, key, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| names_within(v, components, key, out)),
        _ => {}
    }
}

/// The asset names under `key` objects' `field` anywhere in `json` (a
/// scene, a prefab, or an entity's components): the textures of `"Sprite"`s
/// and meshes of `"Model"`s, for loading them first.
#[doc(hidden)]
pub fn asset_names(json: &Value, key: &str, field: &str, out: &mut Vec<String>) {
    components_within(json, key, &mut |component| {
        out.extend(component[field].as_str().map(str::to_string));
    });
}

/// Shows `see` every component called `name` anywhere in `json`.
#[doc(hidden)]
pub fn components_within(json: &Value, name: &str, see: &mut dyn FnMut(&Value)) {
    match json {
        Value::Object(map) => {
            for (key, value) in map {
                if key == name {
                    see(value);
                }
                components_within(value, name, see);
            }
        }
        Value::Array(list) => list.iter().for_each(|v| components_within(v, name, see)),
        _ => {}
    }
}

pub use crate::schema::{FieldNotes, ValueSchema};
/// JSON representation used by reflection.
pub use serde_json as json;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_map_to_kinds() {
        let e: crate::error::Error = ReflectError::UnknownComponent("Nope".into()).into();
        assert_eq!(e.kind(), crate::error::ErrorKind::NotFound);
        let e: crate::error::Error = ReflectError::BadValue {
            component: "A".into(),
            message: "x".into(),
        }
        .into();
        assert_eq!(e.kind(), crate::error::ErrorKind::Json);
    }

    #[test]
    fn only_a_field_that_is_an_entity_loses_its_outside_reference() {
        #[derive(Component, Serialize, serde::Deserialize)]
        struct Aim {
            score: u64,
            targets: Vec<Entity>,
        }
        let mut world = World::new();
        world.reflect::<Aim>();
        let [own, other] = [0, 1].map(|score| world.spawn((Aim { score, targets: vec![] },)));
        let bits = other.to_bits();
        let mut json = json!({ "Aim": { "score": bits, "targets": [own.to_bits(), bits] } });
        let dropped = drop_outside_references(&world, &mut json, &[own].into());
        assert_eq!(dropped, [("Aim".to_string(), "targets[1]".to_string(), other)]);
        assert_eq!(
            json,
            json!({ "Aim": { "score": bits, "targets": [own.to_bits(), Entity::NOBODY.to_bits()] } })
        );
    }

    #[test]
    fn short_names_drop_every_path_but_keep_generics() {
        for (name, short) in [
            ("my_game::units::Health", "Health"),
            ("Health", "Health"),
            ("a::Wrapper<b::Inner>", "Wrapper<Inner>"),
            (
                "a::Map<(b::Key, u8), c::List<[d::e::Item; 4]>>",
                "Map<(Key, u8), List<[Item; 4]>>",
            ),
            ("a::Call<fn(b::In) -> c::Out>", "Call<fn(In) -> Out>"),
            ("a::spawn<b::T>::Local", "Local"),
        ] {
            assert_eq!(short_name(name), short);
        }
    }

    #[test]
    fn merge_replaces_only_given_fields() {
        let mut base = json!({ "a": 1, "b": { "x": 1, "y": 2 }, "c": [1, 2] });
        merge(&mut base, json!({ "b": { "y": 9 }, "c": [3] }));
        assert_eq!(base, json!({ "a": 1, "b": { "x": 1, "y": 9 }, "c": [3] }));
    }
}
