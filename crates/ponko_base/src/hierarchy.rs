//! Entities that are switched off: not drawn ([`Hidden`]) or not there at
//! all ([`Disabled`]). `ponko::hierarchy` sets them.

use ponko_ecs::Component;

/// Not drawn, with everything under it, and otherwise as it was: it moves,
/// collides, sounds and thinks. Set it with
/// `WorldHierarchy::set_hidden`. The
/// [guide](https://ponko.dev/guide/hierarchy.html#hidden-and-disabled) has
/// what it covers.
///
/// Reflected as `Hidden`, so saves, scenes and prefabs keep it. In a file,
/// `"Hidden": { "itself": true }` hides an entity and what hangs off it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Hidden {
    /// The entity was hidden itself: showing its parent doesn't show it.
    pub itself: bool,
    /// Something above it is hidden. Kept by the hierarchy.
    #[field(read_only)]
    pub parent: bool,
}

/// Switched off, with everything under it: not drawn, and no part of physics,
/// sound, animation, navigation or a game's own queries, until it is switched
/// on and goes on where it was.
///
/// Set it with `WorldHierarchy::set_disabled`. The
/// [guide](https://ponko.dev/guide/hierarchy.html#hidden-and-disabled) has
/// what it covers.
///
/// A query skips disabled entities unless it says
/// [`include_disabled`](ponko_ecs::Query::include_disabled) or names this
/// component; `world.get` and the like still reach them.
///
/// Reflected as `Disabled`, so saves, scenes and prefabs keep it. In a file,
/// `"Disabled": { "itself": true }` switches off an entity and what hangs
/// off it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
#[component(disables)]
#[serde(default)]
pub struct Disabled {
    /// The entity was disabled itself: enabling its parent doesn't enable it.
    pub itself: bool,
    /// Something above it is disabled. Kept by the hierarchy.
    #[field(read_only)]
    pub parent: bool,
}
