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
    /// Switches what belongs to `e` without hanging off it.
    fn carry(_world: &mut World, _e: Entity, _on: bool) {}
}

macro_rules! switch {
    ($t:ident $(, $carry:item)?) => {
        impl Switch for $t {
            fn new(itself: bool, parent: bool) -> Self {
                Self { itself, parent }
            }
            fn reasons(self) -> (bool, bool) {
                (self.itself, self.parent)
            }
            $($carry)?
        }
    };
}
switch!(Hidden);
switch!(
    Disabled,
    // A ragdoll's bodies and joints are entities of their own: they rest
    // with it.
    #[cfg(feature = "physics3d")]
    fn carry(world: &mut World, e: Entity, on: bool) {
        let Some(ragdoll) = world.get::<crate::d3::Ragdoll>(e) else {
            return;
        };
        let parts: Vec<Entity> = ragdoll.parts().filter(|&p| world.has::<Self>(p) != on).collect();
        for part in parts {
            if world.is_alive(part) {
                write::<Self>(world, part, on, false);
            }
        }
    }
);

/// Whether what `e` hangs off, or the skeleton whose joint holds it, is
/// switched.
fn above<T: Switch>(world: &World, e: Entity) -> bool {
    if world.parent(e).is_some_and(|p| world.has::<T>(p)) {
        return true;
    }
    #[cfg(feature = "3d")]
    if let Some(held) = world.get::<crate::anim::AttachToJoint>(e) {
        return world.has::<T>(held.skeleton);
    }
    false
}

/// The entities held by skeletons' joints, as (skeleton's entity, held one),
/// sorted: looked up once per pass, and only if it meets a skeleton.
#[derive(Default)]
struct Held(Option<Vec<(Entity, Entity)>>);

impl Held {
    #[cfg(feature = "3d")]
    fn by(&mut self, world: &mut World, e: Entity, out: &mut Vec<Entity>) {
        if !world.has::<crate::anim::Skeleton>(e) {
            return;
        }
        let held = self.0.get_or_insert_with(|| {
            let mut held = Vec::new();
            world
                .query::<(Entity, &crate::anim::AttachToJoint)>()
                .include_disabled()
                .for_each(|(e, a)| held.push((a.skeleton, e)));
            held.sort_unstable();
            held
        });
        let first = held.partition_point(|h| h.0 < e);
        out.extend(held[first..].iter().take_while(|h| h.0 == e).map(|h| h.1));
    }

    #[cfg(not(feature = "3d"))]
    fn by(&mut self, _world: &mut World, _e: Entity, _out: &mut Vec<Entity>) {}
}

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
        pass_on::<T>(world, e, &mut Held::default());
    }
    true
}

/// Takes `e`'s second reason from the entity it hangs off. What hangs off
/// `e` follows if that changed something, or if `e` itself was `touched`.
fn take<T: Switch>(world: &mut World, e: Entity, touched: bool, held: &mut Held) {
    let now = above::<T>(world, e);
    let (itself, parent) = reasons::<T>(world, e);
    // One with neither reason (written so by hand) goes too.
    let stale = parent != now || (touched && !itself && !parent && world.has::<T>(e));
    if stale {
        write::<T>(world, e, itself, now);
    }
    if stale || touched {
        pass_on::<T>(world, e, held);
    }
}

/// Brings what hangs off `e` in line with it, stopping where nothing changes.
fn pass_on<T: Switch>(world: &mut World, e: Entity, held: &mut Held) {
    let mut stack = vec![e];
    // Links that loop (possible only between updates) end here.
    let mut left = world.len();
    while let Some(e) = stack.pop() {
        T::carry(world, e, world.has::<T>(e));
        let mut kids: Vec<Entity> = world.children(e).collect();
        held.by(world, e, &mut kids);
        for kid in kids {
            let on = above::<T>(world, kid);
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
    take::<Hidden>(world, e, false, &mut Held::default());
    take::<Disabled>(world, e, false, &mut Held::default());
}

/// The part of the hierarchy's update: `linked` are the entities whose link
/// changed. Those, and the entities whose switch was written or taken off in
/// some other way than `set_hidden` (a tool, a file, an `insert`), are
/// brought in line with their parents, and what hangs off them with them.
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
    scratch.sort_unstable();
    scratch.dedup();
    let touched = scratch.len();
    // New links matter only while something is switched off, or just was.
    if touched > 0 || world.query::<&T>().include_disabled().count() > 0 {
        scratch.extend_from_slice(linked);
        // What joints hold isn't in `linked`: few entities, compared.
        #[cfg(feature = "3d")]
        world
            .query::<(Entity, &crate::anim::AttachToJoint)>()
            .include_disabled()
            .for_each(|(e, _)| scratch.push(e));
    }
    let mut held = Held::default();
    for (i, &e) in scratch.iter().enumerate() {
        if world.is_alive(e) {
            take::<T>(world, e, i < touched, &mut held);
        }
    }
}
