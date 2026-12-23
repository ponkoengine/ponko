//! Read-only copies of a world: [`World::copy_into`] and [`WorldCopy`], to
//! read a world's state as it was at one moment on another thread (to save,
//! hash or send it) while the world itself goes on changing.
//!
//! A copy is taken column by column: for each archetype its entity list and
//! the columns of the components asked for, a plain byte copy for types
//! without a destructor and `Clone` for the others, like a
//! [`WorldSnapshot`](crate::WorldSnapshot). Unlike a snapshot, a copy is a
//! [`World`] of its own that can be read with the usual queries, and it can
//! leave components out: those are in the copy in name only (zero-sized, no
//! values), so they needn't be `Clone` and cost nothing to copy. The copy
//! keeps the archetype slots, the order of the rows and the entity
//! allocator, so it answers [`World::save_arrangement`] exactly as the world
//! did, and its queries visit entities in the world's order.
//!
//! **Why a column copy.** Measured on a mix of 1M entities in 12
//! archetypes (`cargo run --release -p ponko_bench --bin capture`), copying
//! the columns takes tens of milliseconds where making the reflected save
//! on the game's thread took over a second. Copy-on-write would make the
//! pause shorter still, but every mutable access to a component would have
//! to check whether a capture is in flight; the copy keeps the ECS's hot
//! paths as they are.

use std::alloc::Layout;

use crate::entity::EntitiesState;
use crate::slots::SlotsState;
use crate::snapshot::{SnapshotError, copy_values};
use crate::storage::{Archetype, ComponentId, ComponentInfo};
use crate::world::World;

/// A read-only copy of a [`World`] made by [`World::copy_into`]: the same
/// entities with the same ids, in the same archetypes and order, the same
/// entity allocator, and the values of the components the copy was asked
/// to keep. Read it with [`world`](Self::world), on any thread.
///
/// Keep one and copy into it again and again: it reuses its memory, so
/// copying a world of plain components allocates nothing once the copy has
/// held a world of that size and shape.
///
/// ```
/// use ponko_ecs::{Component, World, WorldCopy};
///
/// #[derive(Component, Clone, Debug, PartialEq)]
/// struct Pos(i32);
///
/// let mut world = World::new();
/// let e = world.spawn((Pos(1),));
/// let mut copy = WorldCopy::new();
/// world.copy_into(&mut copy, |_| true).unwrap();
///
/// world.get_mut::<Pos>(e).unwrap().0 = 5; // the world goes on...
/// let read = std::thread::spawn(move || copy.world().get::<Pos>(e).cloned()); // ...the copy doesn't
/// assert_eq!(read.join().unwrap(), Some(Pos(1)));
/// ```
#[derive(Default)]
pub struct WorldCopy {
    world: World,
    /// The world copied last ([`World::id`]), 0 if none.
    source: u64,
    /// That world's layout when copied, if this copy is laid out like it.
    layout: Option<u64>,
    /// Per component of the source: whether its values are copied.
    values: Vec<bool>,
    /// The next copy's choice, built here to reuse its memory.
    next: Vec<bool>,
    slots: SlotsState,
    entities: EntitiesState,
}

impl std::fmt::Debug for WorldCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldCopy")
            .field("entities", &self.world.len())
            .finish_non_exhaustive()
    }
}

impl WorldCopy {
    /// An empty copy, to copy worlds into.
    ///
    /// ```
    /// assert!(ponko_ecs::WorldCopy::new().world().is_empty());
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The copy, to read. Components left out of it
    /// ([`World::copy_into`]) are unknown to its typed lookups (`get`,
    /// queries): it finds none of them. Their names stay in the archetypes
    /// ([`ComponentInfo::name`]), with no values.
    ///
    /// ```
    /// use ponko_ecs::{Component, World, WorldCopy};
    /// #[derive(Component, Clone)]
    /// struct Pos(i32);
    /// #[derive(Component)]
    /// struct Socket(u32); // not Clone: left out of the copy below
    ///
    /// let mut world = World::new();
    /// let e = world.spawn((Pos(1), Socket(7)));
    /// let pos = world.component_id::<Pos>().unwrap();
    /// let mut copy = WorldCopy::new();
    /// world.copy_into(&mut copy, |id| id == pos).unwrap();
    /// assert_eq!(copy.world().get::<Pos>(e).map(|p| p.0), Some(1));
    /// assert!(copy.world().get::<Socket>(e).is_none());
    /// ```
    #[must_use]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Puts resource `value` into the copy, replacing one of its type: for
    /// what the code that reads the copy needs from the world besides its
    /// components (a copy holds no resources of its own; the next
    /// [`World::copy_into`] leaves them as they are).
    ///
    /// ```
    /// let mut copy = ponko_ecs::WorldCopy::new();
    /// copy.insert_resource(3u32);
    /// assert_eq!(copy.world().get_resource::<u32>(), Some(&3));
    /// ```
    pub fn insert_resource<R: Send + Sync + 'static>(&mut self, value: R) {
        self.world.insert_resource(value);
    }

    /// Takes resource `R` out of the copy, if it has one.
    ///
    /// ```
    /// let mut copy = ponko_ecs::WorldCopy::new();
    /// copy.insert_resource(3u32);
    /// assert_eq!(copy.remove_resource::<u32>(), Some(3));
    /// ```
    pub fn remove_resource<R: Send + Sync + 'static>(&mut self) -> Option<R> {
        self.world.remove_resource::<R>()
    }

    /// The copy as a world of its own, to change.
    #[doc(hidden)]
    #[must_use]
    pub fn into_world(self) -> World {
        self.world
    }

    /// Makes the copy's component registry match `source`'s, with
    /// `self.next` saying which components have values: kept components
    /// keep their description (untracked), the others become zero-sized
    /// placeholders that only keep their name. Starts the copy over (an
    /// empty world) when the source or the choice changed.
    fn register_like(&mut self, source: &World) {
        let same =
            self.source == source.uid && self.world.infos.len() == source.infos.len() && self.values == self.next;
        if same {
            // A `Clone` registered since (`World::register_clone`) is used.
            for ((mine, theirs), &keep) in self.world.infos.iter_mut().zip(&source.infos).zip(&self.values) {
                if keep {
                    mine.clone = theirs.clone;
                }
            }
            return;
        }
        // Everything goes, rows dropped with the old registry's types.
        let resources = std::mem::take(&mut self.world.resources);
        self.world = World::new();
        self.world.resources = resources;
        std::mem::swap(&mut self.values, &mut self.next);
        let world = &mut self.world;
        world.infos.clear();
        world.by_type.clear();
        world.by_name.clear();
        for (i, (info, &keep)) in source.infos.iter().zip(&self.values).enumerate() {
            let id = ComponentId(i as u32);
            let info = if keep {
                if let Some(t) = info.type_id {
                    world.by_type.insert(t, id);
                }
                ComponentInfo {
                    tracked: false,
                    ..info.clone()
                }
            } else {
                ComponentInfo {
                    name: info.name.clone(),
                    layout: Layout::new::<()>(),
                    drop: None,
                    type_id: None,
                    tracked: false,
                    clone: None,
                    described: info.described,
                    disables: info.disables,
                }
            };
            world.infos.push(info);
        }
        for (name, &id) in &source.by_name {
            if self.values[id.index()] {
                world.by_name.insert(name.clone(), id);
            }
        }
        // The empty archetype `World::new` made has no columns: it stays.
        self.source = source.uid;
        self.layout = None;
    }

    /// Drops every row the copy holds.
    fn clear_rows(&mut self) {
        for arch in &mut self.world.archetypes {
            let len = arch.len();
            arch.entities.clear();
            for c in arch.columns.iter() {
                if let Some(drop) = c.drop_fn() {
                    for row in 0..len {
                        // SAFETY: rows below the old length were initialized;
                        // the entity list no longer covers them.
                        unsafe { drop(c.ptr(row)) };
                    }
                }
            }
        }
    }

    /// Lays the archetype slots out as `source`'s are: the same component
    /// set in every slot, no more slots. Rows aren't copied here.
    #[cold]
    #[inline(never)]
    fn lay_out_like(&mut self, source: &World) {
        let world = &mut self.world;
        let n = source.archetypes.len();
        for arch in &mut world.archetypes {
            // Edges may lead to slots that change below.
            arch.add_edges.clear();
            arch.remove_edges.clear();
        }
        world.archetypes.truncate(n);
        for (a, theirs) in source.archetypes.iter().enumerate() {
            if a < world.archetypes.len() && world.archetypes[a].ids == theirs.ids {
                continue;
            }
            let arch = Archetype::new(theirs.ids.clone(), &world.infos);
            if a < world.archetypes.len() {
                world.archetypes[a] = arch;
            } else {
                world.archetypes.push(arch);
            }
        }
        world.archetype_by_ids.clear();
        for (a, theirs) in source.archetypes.iter().enumerate() {
            if !source.slots.is_dead(a) {
                world.archetype_by_ids.insert(theirs.ids.clone(), a);
            }
        }
        world.query_matches.forget_layout();
        world.forget_bundles();
        world.new_layout();
        self.layout = Some(source.layout);
    }

    /// Copies every row of `source` (laid out alike): the kept columns'
    /// values and the entity lists.
    fn copy_rows(&mut self, source: &World) {
        let world = &mut self.world;
        for (theirs, mine) in source.archetypes.iter().zip(world.archetypes.iter_mut()) {
            let rows = theirs.len();
            if rows == 0 {
                continue;
            }
            mine.reserve(rows, &mut world.slots.buffers);
            for ((&id, from), to) in theirs.ids.iter().zip(theirs.columns.iter()).zip(mine.columns.iter()) {
                if !self.values[id.index()] {
                    continue;
                }
                let info = &world.infos[id.index()];
                // SAFETY: `from` holds `rows` initialized values of component
                // `id`, copyable (checked by `copy_into`); `to` is a column
                // of the same component with room for them, in another
                // world, so they don't overlap.
                unsafe { copy_values(info.clone, from.base(), to.base(), rows, info.layout.size()) };
            }
            // Only now do the rows count: a panicking `Clone` above leaks
            // the values made so far, never drops them twice.
            mine.entities.extend_from_slice(&theirs.entities);
        }
    }

    /// After a panic part way through a copy: forgets every row (values
    /// made so far are leaked) and starts the copy over, empty.
    #[cold]
    fn forget_everything(&mut self) {
        for arch in &mut self.world.archetypes {
            arch.entities.clear();
        }
        let resources = std::mem::take(&mut self.world.resources);
        *self = WorldCopy::default();
        self.world.resources = resources;
    }
}

impl World {
    /// An empty world that knows this one's components by the same
    /// [`ComponentId`]s: code made for this world's works on it. For the
    /// engine's scenes, which put prefabs together beside the game's world.
    #[doc(hidden)]
    #[must_use]
    pub fn empty_copy(&self) -> WorldCopy {
        let mut copy = WorldCopy::new();
        copy.next = vec![true; self.infos.len()];
        copy.register_like(self);
        copy
    }

    /// Makes `into` a copy of this world as it is now, to read on another
    /// thread while this world goes on ([`WorldCopy`]): every entity with
    /// its id, in the same archetypes and order, the entity allocator, and
    /// the values of the components `values` picks (called once per
    /// registered component). The others are in the copy in name only.
    /// Whatever `into` held is replaced; its memory is reused, and so are
    /// its resources ([`WorldCopy::insert_resource`]).
    ///
    /// Each component picked must be copyable when an entity has it
    /// ([`ComponentInfo::can_snapshot`]): plain data is copied as bytes,
    /// other types with `Clone`. Hooks don't run, and change detection
    /// isn't copied (the copy tracks nothing).
    ///
    /// ```
    /// use ponko_ecs::{Component, World, WorldCopy};
    ///
    /// #[derive(Component, Clone)]
    /// struct Name(String);
    ///
    /// let mut world = World::new();
    /// let a = world.spawn((Name("crab".into()),));
    /// let mut then = Vec::new();
    /// world.save_arrangement(&mut then);
    /// let mut copy = WorldCopy::new();
    /// world.copy_into(&mut copy, |_| true).unwrap();
    /// world.spawn((Name("bot".into()),));
    /// world.get_mut::<Name>(a).unwrap().0.push('!');
    ///
    /// // The copy is the world as it was, down to the next id it hands out.
    /// let mut now = Vec::new();
    /// copy.world().save_arrangement(&mut now);
    /// assert_eq!(now, then);
    /// assert_eq!(copy.world().len(), 1);
    /// assert_eq!(copy.world().get::<Name>(a).unwrap().0, "crab");
    /// ```
    ///
    /// # Errors
    ///
    /// [`SnapshotError::NotCloneable`] if an entity has a component picked
    /// that can't be copied; `into` is unchanged then.
    ///
    /// If a component's `Clone` panics, `into` is left empty and the panic
    /// goes on.
    pub fn copy_into(
        &self,
        into: &mut WorldCopy,
        mut values: impl FnMut(ComponentId) -> bool,
    ) -> Result<(), SnapshotError> {
        into.next.clear();
        into.next
            .extend((0..self.infos.len()).map(|i| values(ComponentId(i as u32))));
        // Check everything first, so a failed copy leaves `into` as it was.
        for arch in self.archetypes.iter().filter(|a| !a.is_empty()) {
            for &id in arch.ids.iter() {
                let info = &self.infos[id.index()];
                if into.next[id.index()] && !info.can_snapshot() {
                    return Err(SnapshotError::NotCloneable {
                        component: info.name().to_string(),
                    });
                }
            }
        }
        into.register_like(self);
        into.clear_rows();
        if into.layout != Some(self.layout) {
            into.lay_out_like(self);
        }
        let copied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| into.copy_rows(self)));
        if let Err(panic) = copied {
            into.forget_everything();
            std::panic::resume_unwind(panic);
        }
        self.slots.save_state(&mut into.slots);
        into.world.slots.restore_state(&into.slots);
        self.entities.save_state(&mut into.entities);
        into.world.entities.restore_state(&into.entities);
        Ok(())
    }
}
