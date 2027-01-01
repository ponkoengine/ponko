//! Switching entities off and on: [`Hidden`] and [`Disabled`], and how the
//! hierarchy passes them on.

use ponko_ecs::{Changed, Component, Entity, Tick, World};

use super::WorldHierarchy;
pub use ponko_base::hierarchy::{Disabled, Hidden};
#[cfg(feature = "3d")]
use ponko_base::joint::AttachToJoint;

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
    fn carry(world: &mut World, e: Entity, on: bool) {
        let mut parts = Vec::new();
        for belongings in ::inventory::iter::<Belongings> {
            (belongings.0)(world, e, &mut parts);
        }
        for part in parts {
            if world.is_alive(part) && world.has::<Self>(part) != on {
                write::<Self>(world, part, on, false);
            }
        }
    }
);

/// Finds the entities that belong to another one without hanging off it, as
/// the bodies of a ragdoll do: they are disabled with it. Whoever has such
/// entities puts one on the list with `inventory::submit!`.
#[doc(hidden)]
pub struct Belongings(pub fn(&World, Entity, &mut Vec<Entity>));

::inventory::collect!(Belongings);

/// Whether what `e` hangs off, or the skeleton whose joint holds it, is
/// switched.
fn above<T: Switch>(world: &World, e: Entity) -> bool {
    let parent = world.parent(e).is_some_and(|p| world.has::<T>(p));
    #[cfg(feature = "3d")]
    if !parent && let Some(held) = world.get::<AttachToJoint>(e) {
        return world.has::<T>(held.skeleton);
    }
    parent
}

#[cfg(feature = "3d")]
use joints::held;

/// The entities the joints of `e` hold.
#[cfg(not(feature = "3d"))]
fn held(_world: &mut World, _e: Entity, _out: &mut Vec<Entity>) {}

/// Which entities the joints of each skeleton hold: looked up once between
/// two updates of the hierarchy, however many skeletons are switched, and
/// kept up by hooks until the next one.
#[cfg(feature = "3d")]
mod joints {
    use std::collections::HashMap;

    use ponko_ecs::{Entity, HookWorld, World};

    use ponko_base::joint::AttachToJoint;

    /// The end of a skeleton's list.
    const END: usize = usize::MAX;

    #[derive(Default)]
    struct Held {
        /// Whether `list` has every held entity. What it has may be out of
        /// date: the caller asks the entity itself.
        complete: bool,
        /// Each skeleton's latest place in `list`.
        last: HashMap<Entity, usize>,
        /// A held entity, and the place of the one before it on its skeleton.
        list: Vec<(Entity, usize)>,
        /// How long `list` may get before it is looked up again.
        most: usize,
    }

    /// A restored snapshot has other entities: looked up again there.
    impl Clone for Held {
        fn clone(&self) -> Self {
            Self::default()
        }
    }

    impl Held {
        fn push(&mut self, skeleton: Entity, e: Entity) {
            let before = self.last.insert(skeleton, self.list.len()).unwrap_or(END);
            self.list.push((e, before));
        }

        fn forget(&mut self) {
            self.complete = false;
            self.last.clear();
            self.list.clear();
        }
    }

    /// In a world whose hooks are registered.
    struct Watched;

    /// Notes from now on what is given to a joint or taken off one.
    pub(in crate::hierarchy) fn watch(world: &mut World) {
        if world.get_resource::<Watched>().is_some() {
            return;
        }
        world.insert_resource(Watched);
        world.insert_resource(Held::default());
        world.snapshot_resource::<Held>();
        world.track_changes::<AttachToJoint>();
        world.on_add::<AttachToJoint>(|world, e| {
            if let Some(skeleton) = world.get::<AttachToJoint>(e).map(|a| a.skeleton) {
                given(world, skeleton, e);
            }
        });
        world.on_replace::<AttachToJoint>(|world, e, new| given(world, new.skeleton, e));
    }

    fn given(world: &mut HookWorld, skeleton: Entity, e: Entity) {
        if let Some(held) = world.get_resource_mut::<Held>().filter(|h| h.complete) {
            if held.list.len() < held.most {
                held.push(skeleton, e);
            } else {
                held.forget();
            }
        }
    }

    /// The entities the joints of `skeleton` hold.
    pub(super) fn held(world: &mut World, skeleton: Entity, out: &mut Vec<Entity>) {
        watch(world);
        let mut held = world.get_resource_mut::<Held>().map(std::mem::take).unwrap_or_default();
        if !held.complete {
            held.forget();
            world
                .query::<(Entity, &AttachToJoint)>()
                .include_disabled()
                .for_each(|(e, a)| held.push(a.skeleton, e));
            held.most = held.list.len() * 2 + 1024;
            held.complete = true;
        }
        let from = out.len();
        let mut at = held.last.get(&skeleton).copied().unwrap_or(END);
        while let Some(&(e, before)) = held.list.get(at) {
            out.push(e);
            at = before;
        }
        // In the same order however the list came about.
        out[from..].sort_unstable();
        match world.get_resource_mut::<Held>() {
            Some(kept) => *kept = held,
            None => world.insert_resource(held),
        }
    }

    /// The hierarchy was updated: a link written in place shows from now on.
    pub(super) fn forget(world: &mut World) {
        if let Some(held) = world.get_resource_mut::<Held>().filter(|h| h.complete) {
            held.forget();
        }
    }
}
#[cfg(feature = "3d")]
pub(super) use joints::watch as watch_joints;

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
    let was = reasons::<T>(world, e);
    let now = (on, above::<T>(world, e));
    if was != now {
        write::<T>(world, e, now.0, now.1);
        pass_on::<T>(world, e);
    }
    true
}

/// Takes `e`'s second reason from the entity it hangs off. What hangs off
/// `e` follows if that changed something, or if `e` itself was `touched`.
fn take<T: Switch>(world: &mut World, e: Entity, touched: bool) {
    let now = above::<T>(world, e);
    let (itself, parent) = reasons::<T>(world, e);
    // One with neither reason (written so by hand) goes too.
    let stale = parent != now || (touched && !itself && !parent && world.has::<T>(e));
    if stale {
        write::<T>(world, e, itself, now);
    }
    if stale || touched {
        pass_on::<T>(world, e);
    }
}

/// Brings what hangs off `e` in line with it, stopping where nothing changes.
fn pass_on<T: Switch>(world: &mut World, e: Entity) {
    let mut stack = vec![e];
    // Links that loop (possible only between updates) end here.
    let mut left = world.len();
    while let Some(e) = stack.pop() {
        T::carry(world, e, world.has::<T>(e));
        let mut kids: Vec<Entity> = world.children(e).collect();
        held(world, e, &mut kids);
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
    take::<Hidden>(world, e, false);
    take::<Disabled>(world, e, false);
}

/// The part of the hierarchy's update: `linked` are the entities whose link
/// changed. Those, and the entities whose switch was written or taken off in
/// some other way than `set_hidden` (a tool, a file, an `insert`), are
/// brought in line with their parents, and what hangs off them with them.
pub(super) fn follow(world: &mut World, since: Tick, linked: &[Entity], scratch: &mut Vec<Entity>) {
    follow_one::<Hidden>(world, since, linked, scratch);
    follow_one::<Disabled>(world, since, linked, scratch);
    #[cfg(feature = "3d")]
    joints::forget(world);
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
    if touched > 0 || !world.query::<&T>().include_disabled().is_empty() {
        scratch.extend_from_slice(linked);
        // What joints hold, or did until now, isn't in `linked`: few
        // entities, compared.
        #[cfg(feature = "3d")]
        {
            scratch.extend_from_slice(world.removed_since::<AttachToJoint>(since));
            world
                .query::<(Entity, &AttachToJoint)>()
                .include_disabled()
                .for_each(|(e, _)| scratch.push(e));
        }
    }
    for (i, &e) in scratch.iter().enumerate() {
        if world.is_alive(e) {
            take::<T>(world, e, i < touched);
        }
    }
}
