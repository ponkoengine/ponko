//! Resources that reflect themselves (`#[derive(Resource)]`), and the word at
//! a save for those that nothing reflects.

use std::collections::{BTreeMap, HashSet};

use ponko_ecs::World;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{ReflectError, ReflectedResource, Registry, Source, add_resource, registry, registry_mut, short_name};

/// One entry of the list: a type with `#[derive(Resource)]`.
#[doc(hidden)]
pub struct DerivedResource {
    type_name: fn() -> &'static str,
    wish: ResourceWish,
}

/// What the derive found out of a type and its `#[resource(..)]`.
#[doc(hidden)]
pub struct ResourceWish {
    pub name: Option<&'static str>,
    pub no_reflect: bool,
    pub no_save: bool,
    pub no_snapshot: bool,
    /// What reflects it, if it has serde's traits.
    pub reflects: fn() -> Option<Reflects>,
    /// What puts it in snapshots, if it is `Clone`.
    pub snapshots: fn() -> Option<TakesAlong>,
}

/// Reflects a resource under the name given, else its type's.
#[doc(hidden)]
pub type Reflects = fn(&mut World, Option<&str>);

/// Puts a resource in the snapshots of a world.
#[doc(hidden)]
pub type TakesAlong = fn(&mut World);

impl DerivedResource {
    #[doc(hidden)]
    #[must_use]
    pub const fn of<R: Send + Sync + 'static>(wish: ResourceWish) -> Self {
        Self {
            type_name: std::any::type_name::<R>,
            wish,
        }
    }
}

::inventory::collect!(DerivedResource);

/// As [`Probe`](super::Probe), for resources: what a type that is no
/// component has.
#[doc(hidden)]
pub struct ResourceProbe<R>(std::marker::PhantomData<fn() -> R>);

impl<R> ResourceProbe<R> {
    #[doc(hidden)]
    pub const NEW: Self = ResourceProbe(std::marker::PhantomData);
}

#[doc(hidden)]
pub trait ViaSerdeResource {
    #[doc(hidden)]
    fn reflect(&self) -> Option<Reflects>;
}

impl<R: Send + Sync + 'static + Serialize + DeserializeOwned> ViaSerdeResource for &ResourceProbe<R> {
    fn reflect(&self) -> Option<Reflects> {
        Some(|world, name| add_resource::<R>(world, name, Source::Derive))
    }
}

#[doc(hidden)]
pub trait NotSerdeResource {
    #[doc(hidden)]
    fn reflect(&self) -> Option<Reflects>;
}

impl<R> NotSerdeResource for ResourceProbe<R> {
    fn reflect(&self) -> Option<Reflects> {
        None
    }
}

#[doc(hidden)]
pub trait ViaCloneResource {
    #[doc(hidden)]
    fn snapshot(&self) -> Option<TakesAlong>;
}

impl<R: Send + Sync + 'static + Clone> ViaCloneResource for &ResourceProbe<R> {
    fn snapshot(&self) -> Option<TakesAlong> {
        Some(World::__snapshot_derived_resource::<R>)
    }
}

#[doc(hidden)]
pub trait NotCloneResource {
    #[doc(hidden)]
    fn snapshot(&self) -> Option<TakesAlong>;
}

impl<R> NotCloneResource for ResourceProbe<R> {
    fn snapshot(&self) -> Option<TakesAlong> {
        None
    }
}

fn all() -> impl Iterator<Item = &'static DerivedResource> {
    ::inventory::iter::<DerivedResource>.into_iter()
}

/// Reflects every resource that derives `Resource` and serde's traits, and
/// has snapshots take along those that are `Clone`.
pub(super) fn take_in(world: &mut World) {
    let mut types: Vec<_> = all().map(|r| ((r.type_name)(), &r.wish)).collect();
    // The linker's order means nothing: tools list resources in this one.
    types.sort_unstable_by_key(|(name, _)| *name);
    for (type_name, wish) in types {
        if !wish.no_reflect
            && let Some(reflect) = (wish.reflects)()
        {
            reflect(world, wish.name);
            if wish.no_save {
                registry_mut(world).not_saved.insert(type_name.to_string());
            }
        }
        if !wish.no_snapshot
            && let Some(snapshot) = (wish.snapshots)()
        {
            snapshot(world);
        }
    }
}

/// Resources that reflect themselves under a name another has.
#[derive(Clone, Default)]
pub(crate) struct ResourceClashes {
    /// The Rust types that want each name, those without one.
    types: BTreeMap<String, Vec<String>>,
}

impl ResourceClashes {
    /// Whether nobody may have `name`, or a resource that reflects itself
    /// may not.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.types.contains_key(name)
    }

    pub(crate) fn add(&mut self, name: &str, type_name: &str) {
        let types = self.types.entry(name.to_string()).or_default();
        if !types.iter().any(|t| t == type_name) {
            types.push(type_name.to_string());
        }
    }

    /// Whether this type is one of those that want the same name.
    fn involve(&self, type_name: &str) -> bool {
        self.types.values().flatten().any(|t| t == type_name)
    }

    fn all(&self) -> impl Iterator<Item = ReflectError> {
        self.types.iter().map(|(name, types)| ReflectError::ResourceNameClash {
            name: name.clone(),
            types: types.clone(),
        })
    }

    pub(crate) fn get(&self, name: &str) -> Option<ReflectError> {
        self.all()
            .find(|e| matches!(e, ReflectError::ResourceNameClash { name: n, .. } if n == name))
    }
}

pub(super) fn report_clashes(reg: &Registry) {
    for error in reg.resource_clashes.all() {
        ponko_base::log::error(&format!("ponko: {error}"));
    }
}

/// Whether `#[resource(no_snapshot)]` says that the resource with this Rust
/// type name stays when the game goes back in time.
#[doc(hidden)]
#[must_use]
pub fn stays_in_time(type_name: &str) -> bool {
    all().any(|r| r.wish.no_snapshot && (r.type_name)() == type_name)
}

/// Notes that the resource with this Rust type name comes from a file, so
/// that nobody misses it in a save.
#[doc(hidden)]
pub fn resource_from_file(world: &mut World, type_name: &str) {
    let told = &registry_mut(world).told;
    told.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(type_name.to_string());
}

/// Says once per world and type, while a game is made, which of its own
/// resources a save leaves out, and what puts them in.
pub(crate) fn report_not_saved(world: &World) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(reg) = registry(world) else { return };
    let mut told = reg.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut left: Vec<&str> = world
        .__resource_types()
        .filter(|name| !ponko_base::parts::has(name) && !told.contains(*name))
        .collect();
    if left.is_empty() {
        return;
    }
    let reflected: HashSet<&str> = reg.resources.iter().map(|r| r.type_name.as_str()).collect();
    left.retain(|name| !reflected.contains(name) && !reg.resource_clashes.involve(name));
    // Whatever becomes of them, they needn't be looked at again.
    told.extend(left.iter().map(|name| (*name).to_string()));
    left.retain(|name| !all().any(|r| r.wish.no_reflect && (r.type_name)() == *name));
    if left.is_empty() {
        return;
    }
    left.sort_unstable();
    let lines: Vec<String> = left
        .iter()
        .map(|name| format!("`{}` ({})", short_name(name), why(name)))
        .collect();
    ponko_base::say!(
        Warn,
        "this save leaves out resources of the game, so a load doesn't bring them back: {}. Mark one that needn't be \
         saved with `#[derive(Resource)]` and `#[resource(no_reflect)]`; this is said once for each",
        lines.join(", ")
    );
}

/// What puts the resource with this Rust type name in saves.
fn why(type_name: &str) -> String {
    let name = short_name(type_name);
    if all().any(|r| (r.type_name)() == type_name) {
        "derive Serialize and Deserialize for it too".to_string()
    } else if type_name.contains('<') {
        format!("call `ctx.world.reflect_resource::<{name}>()` in setup")
    } else if type_name.contains("::") {
        "derive Resource, Serialize and Deserialize for it".to_string()
    } else {
        "describe its fields with `reflect_resource`".to_string()
    }
}

impl Registry {
    /// Lists `r`, or not: a name belongs to one resource. What a game or the
    /// engine reflects with a call goes before what reflects itself, and of
    /// two that reflect themselves nobody has the name. Whether it is listed.
    pub(crate) fn add_resource(&mut self, r: ReflectedResource, source: Source) -> bool {
        let taken = self.resource_by_name.get(&r.name).copied();
        if source == Source::Derive {
            if let Some(i) = taken {
                let other = self.resources[i].type_name.clone();
                self.resource_clashes.add(&r.name, &other);
                self.resource_clashes.add(&r.name, &r.type_name);
                if self.derived_resources.contains(&other) {
                    self.drop_resource(i);
                }
                return false;
            }
            if self.resource_clashes.has(&r.name) {
                self.resource_clashes.add(&r.name, &r.type_name);
                return false;
            }
            self.derived_resources.insert(r.type_name.clone());
        } else if let Some(i) = taken {
            let other = self.resources[i].type_name.clone();
            self.resource_clashes.add(&r.name, &other);
            self.resource_clashes.add(&r.name, &r.type_name);
            self.drop_resource(i);
        }
        self.resource_by_name.insert(r.name.clone(), self.resources.len());
        self.resources.push(r);
        true
    }

    fn drop_resource(&mut self, i: usize) {
        let gone = self.resources.remove(i);
        self.resource_hashers.remove(&gone.name);
        self.resource_schemas.remove(&gone.name);
        self.resource_by_name.clear();
        for (i, r) in self.resources.iter().enumerate() {
            self.resource_by_name.insert(r.name.clone(), i);
        }
    }
}
