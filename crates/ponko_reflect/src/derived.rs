//! Components and resources that reflect themselves: the lists
//! `#[derive(Component)]` and `#[derive(Resource)]` make at link time, and
//! what happens when two types want one name.

use std::collections::BTreeSet;

use ponko_ecs::__derive::{Described, Reflect};
use ponko_ecs::{Component, ComponentId, ComponentInfo, World};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{ReflectError, Registry, Source, registry, short_name};

pub(crate) mod resources;

/// What `#[derive(Component)]` and `#[derive(Resource)]` use. Not part of the
/// API.
#[doc(hidden)]
pub mod __derive_reflect {
    pub use super::resources::{
        DerivedResource, NotCloneResource, NotSerdeResource, ResourceProbe, ResourceWish, ViaCloneResource,
        ViaSerdeResource,
    };
    pub use super::{DerivedComponent, NotSerde, Probe, ViaSerde};
    pub use ponko_base::notes::{DefaultOf, FieldNote, HasDefault, NoDefault, TypeNotes, VariantNote, submit};
}

/// One entry of the list: a component whose derive ran in a crate that uses
/// the engine, with or without serde's traits.
#[doc(hidden)]
pub struct DerivedComponent {
    type_name: fn() -> &'static str,
    described: fn() -> Described,
    register: fn(&mut World),
}

impl DerivedComponent {
    #[doc(hidden)]
    #[must_use]
    pub const fn of<T: Component>() -> Self {
        Self {
            type_name: std::any::type_name::<T>,
            described: T::__described,
            register: super::register::<T>,
        }
    }
}

::inventory::collect!(DerivedComponent);

/// How the derive learns whether a type has serde's traits, as
/// `ponko_ecs`'s snapshot probe does for `Clone`:
/// `(&&Probe::<T>::NEW).reflect()` picks [`ViaSerde`] if it does, else
/// [`NotSerde`].
#[doc(hidden)]
pub struct Probe<T>(std::marker::PhantomData<fn() -> T>);

impl<T> Probe<T> {
    #[doc(hidden)]
    pub const NEW: Self = Probe(std::marker::PhantomData);
}

#[doc(hidden)]
pub trait ViaSerde {
    #[doc(hidden)]
    fn reflect(&self) -> Reflect;
}

impl<T: Component + Serialize + DeserializeOwned> ViaSerde for &Probe<T> {
    fn reflect(&self) -> Reflect {
        Reflect::Serde(|world| super::add::<T>(world, None, Source::Derive))
    }
}

#[doc(hidden)]
pub trait NotSerde {
    #[doc(hidden)]
    fn reflect(&self) -> Reflect;
}

impl<T> NotSerde for Probe<T> {
    fn reflect(&self) -> Reflect {
        Reflect::Unknown
    }
}

/// Reflects every component of the program that derives `Component`,
/// `Serialize` and `Deserialize`, and sees to the resources that derive
/// `Resource`.
#[doc(hidden)]
pub fn reflect_derived(world: &mut World) {
    let mut types: Vec<_> = ::inventory::iter::<DerivedComponent>
        .into_iter()
        .filter_map(|c| match (c.described)().reflect {
            Reflect::Serde(add) => Some(((c.type_name)(), add)),
            _ => None,
        })
        .collect();
    // The linker's order means nothing: tools list components in this one.
    types.sort_unstable_by_key(|(name, _)| *name);
    for (_, add) in types {
        add(world);
    }
    resources::take_in(world);
}

/// What registers the derived component with Rust type name `type_name`.
pub(super) fn register_of(type_name: &str) -> Option<fn(&mut World)> {
    ::inventory::iter::<DerivedComponent>
        .into_iter()
        .find(|c| (c.type_name)() == type_name)
        .map(|c| c.register)
}

/// The name component `T` is reflected under unless the game says
/// otherwise (`reflect_as`).
#[doc(hidden)]
pub fn default_name<T: Component>() -> String {
    T::__described()
        .name
        .map_or_else(|| short_name(std::any::type_name::<T>()), str::to_string)
}

/// The name component `id` has in saves, prefabs and tools.
#[doc(hidden)]
pub fn name_of(world: &World, id: ComponentId) -> String {
    let info = world.component_info(id);
    registry(world)
        .and_then(|reg| reg.renamed.get(info.name()).cloned())
        .or_else(|| info.__described().name.map(str::to_string))
        .unwrap_or_else(|| short_name(info.name()))
}

/// The error for `name` if more than one type wants it.
#[doc(hidden)]
pub fn clash(reg: &Registry, name: &str) -> Option<ReflectError> {
    let types = reg.clashes.get(name)?;
    Some(ReflectError::NameClash {
        name: name.to_string(),
        types: types.iter().map(|&i| reg.list[i].type_name.clone()).collect(),
    })
}

/// Tells the developer about names that more than one component or resource
/// still has after setup: nothing that needs such a name works.
#[doc(hidden)]
pub fn report_clashes(world: &World) {
    let Some(reg) = registry(world) else { return };
    let mut names: Vec<&String> = reg.clashes.keys().collect();
    names.sort_unstable();
    for error in names.into_iter().filter_map(|name| clash(reg, name)) {
        ponko_base::log::error(&format!("ponko: {error}"));
    }
    resources::report_clashes(reg);
}

/// Says once per world and component that a save leaves it out, and why.
/// `left_out` has the components with the number of entities.
#[doc(hidden)]
pub fn report_not_saved(world: &World, left_out: &[(ComponentId, usize)]) {
    let Some(reg) = registry(world) else { return };
    let mut told = reg.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut lines = Vec::new();
    for &(id, count) in left_out {
        let info = world.component_info(id);
        if matches!(info.__described().reflect, Reflect::Never) || told.contains(info.name()) {
            continue;
        }
        told.insert(info.name().to_string());
        let entities = if count == 1 {
            "1 entity"
        } else {
            &format!("{count} entities")
        };
        lines.push(format!(
            "`{}` on {entities} ({})",
            name_of(world, id),
            why_not_saved(info)
        ));
    }
    if !lines.is_empty() {
        lines.sort_unstable();
        ponko_base::log::error(&format!(
            "ponko: this save leaves out components that can't be saved: {}. Mark a component of yours that needn't be \
             saved with `#[component(no_reflect)]`; this is said once for each",
            lines.join(", ")
        ));
    }
}

/// Why nothing reflects a component, and what to do about it.
fn why_not_saved(info: &ComponentInfo) -> String {
    let name = short_name(info.name());
    if ponko_base::parts::has(info.name()) {
        "an engine component without a saved form: add it again after a load".to_string()
    } else if matches!(info.__described().reflect, Reflect::Serde(_)) {
        // The list lacks it: a world not made by `Game`, or a linker that
        // dropped the entry.
        format!("call `ctx.world.reflect::<{name}>()` in setup: it isn't in this world's list of components")
    } else if name.contains('<') {
        format!("a generic type: call `ctx.world.reflect::<{name}>()` in setup")
    } else {
        "derive Component, Serialize and Deserialize for it; describe the fields of a C or C++ one".to_string()
    }
}

/// Components and resources already named as missing in a save, by type name. Shared
/// with the captures of a world, which save on other threads.
pub(super) type Told = std::sync::Arc<std::sync::Mutex<BTreeSet<String>>>;
