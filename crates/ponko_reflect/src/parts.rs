//! What a part of the engine adds to saves, schemas and hashes besides its
//! components. Each part says it in its own file, with
//! `::inventory::submit! { Part::File(..) }`, so reflection names none of
//! them.

use ponko_ecs::{Entity, World, WorldCopy};
use serde_json::Value;

/// One thing a part of the engine adds.
#[doc(hidden)]
pub enum Part {
    /// A kind of file of the engine's, as [`schema_item`](super::schema_item)
    /// has it: listed under `"files"` in the schema.
    File(fn() -> Value),
    /// The game's collision layers, for the fields that name one.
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
    MadeAgain {
        component: fn(&World) -> Option<ponko_ecs::ComponentId>,
        by: fn(&World) -> Option<ponko_ecs::ComponentId>,
    },
}

::inventory::collect!(Part);

/// All of them, in no order.
#[doc(hidden)]
pub fn all() -> impl Iterator<Item = &'static Part> {
    ::inventory::iter::<Part>.into_iter()
}

/// [`Part::Layers`]' one.
#[doc(hidden)]
pub struct Layer {
    #[doc(hidden)]
    pub name: String,
    /// The names of those it touches.
    #[doc(hidden)]
    pub touches: Vec<String>,
}

/// [`Part::Stepped`]'s component.
#[doc(hidden)]
pub struct Stepped {
    /// Its name in saves.
    #[doc(hidden)]
    pub component: &'static str,
    /// Where the last step put the entities that are drawn elsewhere.
    #[doc(hidden)]
    pub at: fn(&World) -> SteppedAt,
    /// Drops what is known of them: a load replaced them.
    #[doc(hidden)]
    pub forget: fn(&mut World),
}

/// An entity's value of the last step as JSON; `None` if it is drawn there.
pub(crate) type SteppedAt = Box<dyn Fn(Entity) -> Option<Value> + Send + Sync>;

/// Gives `copy` the resource `R` of `world`, or none if that has none.
#[doc(hidden)]
pub fn share<R: Clone + Send + Sync + 'static>(world: &World, copy: &mut WorldCopy) {
    match world.get_resource::<R>() {
        Some(r) => copy.insert_resource(r.clone()),
        None => drop(copy.remove_resource::<R>()),
    }
}
