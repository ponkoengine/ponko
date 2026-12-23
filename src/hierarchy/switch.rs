//! Switching entities off and on: [`Hidden`] and [`Disabled`], and how the
//! hierarchy passes them on.

use ponko_ecs::{Changed, Component, Entity, Tick, World};

use super::WorldHierarchy;

/// Not drawn, with everything under it, and otherwise as it was: it moves,
/// collides, sounds and thinks. Set it with
/// [`set_hidden`](WorldHierarchy::set_hidden). The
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
    pub parent: bool,
}

/// Switched off, with everything under it: not drawn, and no part of
/// physics, sound, animation, navigation or a game's own queries, until it
/// is switched on and goes on where it was. Set it with
/// [`set_disabled`](WorldHierarchy::set_disabled). The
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
///
/// ```
/// use ponko::hierarchy::Disabled;
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Enemy;
///
/// let mut world = World::new();
/// let e = world.spawn((Enemy,));
/// world.set_disabled(e, true);
/// assert_eq!(world.query::<&Enemy>().count(), 0);
/// assert_eq!(world.query::<&Enemy>().include_disabled().count(), 1);
/// assert_eq!(world.query::<Entity>().filter::<With<Disabled>>().iter().next(), Some(e));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
#[component(disables)]
#[serde(default)]
pub struct Disabled {
    /// The entity was disabled itself: enabling its parent doesn't enable it.
    pub itself: bool,
    /// Something above it is disabled. Kept by the hierarchy.
    pub parent: bool,
}

/// [`Hidden`] or [`Disabled`]: on an entity while either reason holds.
pub(super) trait Switch: Component + Copy + Default {
    fn new(itself: bool, parent: bool) -> Self;
    /// (itself, parent)
    fn reasons(self) -> (bool, bool);
}

macro_rules! switch {
    ($t:ident) => {
        impl Switch for $t {
            fn new(itself: bool, parent: bool) -> Self {
                Self { itself, parent }
            }
            fn reasons(self) -> (bool, bool) {
                (self.itself, self.parent)
            }
        }
    };
}
switch!(Hidden);
switch!(Disabled);

fn reasons<T: Switch>(world: &World, e: Entity) -> (bool, bool) {
    world.get::<T>(e).map_or((false, false), |s| s.reasons())
}

/// Sets both reasons. An entity with neither has no component.
fn write<T: Switch>(world: &mut World, e: Entity, itself: bool, parent: bool) {
    if itself || parent {
        world.insert(e, T::new(itself, parent));
    } else {
        world.remove::<T>(e);
    }
}

/// Switches `e` itself, and passes it on. `false` if `e` is dead.
pub(super) fn set<T: Switch>(world: &mut World, e: Entity, on: bool) -> bool {
    if !world.is_alive(e) {
        return false;
    }
    let (itself, parent) = reasons::<T>(world, e);
    if itself != on {
        write::<T>(world, e, on, parent);
        pass_on::<T>(world, e);
    }
    true
}

/// Takes `e`'s second reason from the entity it hangs off, and passes it on.
fn take<T: Switch>(world: &mut World, e: Entity) {
    let above = world.parent(e).is_some_and(|p| world.has::<T>(p));
    let (itself, parent) = reasons::<T>(world, e);
    // One with neither reason (written so by hand) goes too.
    if parent != above || (world.has::<T>(e) && !itself && !parent) {
        write::<T>(world, e, itself, above);
    }
    pass_on::<T>(world, e);
}

/// Brings what hangs off `e` in line with it, stopping where nothing changes.
fn pass_on<T: Switch>(world: &mut World, e: Entity) {
    let mut stack = vec![e];
    // Links that loop (possible only between updates) end here.
    let mut left = world.len();
    while let Some(e) = stack.pop() {
        let on = world.has::<T>(e);
        let kids: super::List = world.children(e).collect();
        for kid in kids {
            let (itself, parent) = reasons::<T>(world, kid);
            if parent == on || left == 0 {
                continue;
            }
            left -= 1;
            write::<T>(world, kid, itself, on);
            // Hidden itself, its children were hidden already.
            if !itself {
                stack.push(kid);
            }
        }
    }
}

/// `e`'s parent changed.
pub(super) fn relinked(world: &mut World, e: Entity) {
    take::<Hidden>(world, e);
    take::<Disabled>(world, e);
}

/// The part of the hierarchy's update: `scratch` starts with the entities
/// whose link changed. Those, and the entities whose switch was written or
/// taken off in some other way than `set_hidden` (a tool, a file, an
/// `insert`), are brought in line with their parents, and what hangs off
/// them with them.
pub(super) fn follow(world: &mut World, since: Tick, linked: &[Entity], scratch: &mut Vec<Entity>) {
    follow_one::<Hidden>(world, since, linked, scratch);
    follow_one::<Disabled>(world, since, linked, scratch);
}

fn follow_one<T: Switch>(world: &mut World, since: Tick, linked: &[Entity], scratch: &mut Vec<Entity>) {
    scratch.clear();
    scratch.extend_from_slice(world.removed_since::<T>(since));
    world
        .query::<Entity>()
        .filter::<Changed<T>>()
        .include_disabled()
        .since(since)
        .for_each(|e| scratch.push(e));
    // A new link matters only while something is switched off.
    if !linked.is_empty() && (!scratch.is_empty() || world.query::<&T>().include_disabled().count() > 0) {
        scratch.extend_from_slice(linked);
    }
    scratch.sort_unstable();
    scratch.dedup();
    for &e in scratch.iter() {
        if world.is_alive(e) {
            take::<T>(world, e);
        }
    }
}
