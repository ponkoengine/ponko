//! Water, hashed without its looks.

use ponko_ecs::World;

use super::{Registry, WorldReflect, hash};

/// Reflects [`Water`](crate::water::Water): what it is, not what draws it.
/// Hashed without its looks, which a game may set on each machine by itself.
pub(crate) fn reflect_water(world: &mut World) {
    world.reflect::<crate::water::Water>();
    let hash = hash::of_played::<crate::water::Water>(|water, h| h.value(&water.simulated()));
    world.resource_mut::<Registry>().hashers.insert("Water".into(), hash);
}
