//! What a part of the engine adds to saves, schemas and hashes besides its
//! components. Each part says it in its own file, with
//! `::inventory::submit! { Part::File(..) }`, so reflection names none of
//! them.

use ponko_ecs::{Entity, World, WorldCopy};
use serde_json::Value;

/// One thing a part of the engine adds.
pub(crate) enum Part {
    /// A kind of file of the engine's, as [`schema_item`](super::schema_item)
    /// has it: listed under `"files"` in the schema.
    File(fn() -> Value),
    /// The game's collision layers, for the fields that name one.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    Layers(fn(&World) -> Option<Vec<Layer>>),
    /// A resource that the components' JSON is made with (the names of
    /// loaded files), for a copy of the world: usually [`share`].
    Shared(fn(&World, &mut WorldCopy)),
    /// A resource that is each player's own and no part of the world's hash,
    /// by its type's name.
    Unhashed(fn() -> &'static str),
    /// A component that frames draw somewhere between two steps: a save has
    /// where the last step put it.
    Stepped(Stepped),
    /// A component that isn't saved because the one beside it makes it again.
    #[cfg(feature = "3d")]
    MadeAgain {
        component: fn(&World) -> Option<ponko_ecs::ComponentId>,
        by: fn(&World) -> Option<ponko_ecs::ComponentId>,
    },
}

::inventory::collect!(Part);

/// All of them, in no order.
pub(super) fn all() -> impl Iterator<Item = &'static Part> {
    ::inventory::iter::<Part>.into_iter()
}

/// [`Part::Layers`]' one.
#[cfg(any(feature = "physics", feature = "physics3d"))]
pub(crate) struct Layer {
    pub(crate) name: String,
    /// The names of those it touches.
    pub(crate) touches: Vec<String>,
}

/// [`Part::Stepped`]'s component.
pub(crate) struct Stepped {
    /// Its name in saves.
    pub(crate) component: &'static str,
    /// Where the last step put the entities that are drawn elsewhere.
    pub(crate) at: fn(&World) -> SteppedAt,
    /// Drops what is known of them: a load replaced them.
    pub(crate) forget: fn(&mut World),
}

/// An entity's value of the last step as JSON; `None` if it is drawn there.
pub(crate) type SteppedAt = Box<dyn Fn(Entity) -> Option<Value> + Send + Sync>;

/// Gives `copy` the resource `R` of `world`, or none if that has none.
pub(crate) fn share<R: Clone + Send + Sync + 'static>(world: &World, copy: &mut WorldCopy) {
    match world.get_resource::<R>() {
        Some(r) => copy.insert_resource(r.clone()),
        None => drop(copy.remove_resource::<R>()),
    }
}
