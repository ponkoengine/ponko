//! Entity ids and the allocator that hands them out.

use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A handle to a thing in the [`World`](crate::World). Cheap to copy and store.
///
/// Handles are generational: after an entity is despawned, its old handle stays
/// dead even if the slot is reused, so `world.get(old)` returns `None` instead
/// of someone else's data.
///
/// ```
/// use ponko_ecs::{Component, World};
/// #[derive(Component)]
/// struct Tag;
/// let mut world = World::new();
/// let a = world.spawn((Tag,));
/// let copy = a; // handles are `Copy`
/// world.despawn(a);
/// let b = world.spawn((Tag,)); // may reuse the slot ...
/// assert!(world.is_alive(b));
/// assert!(!world.is_alive(copy)); // ... but the old handle stays dead
/// assert_ne!(a, b);
/// ```
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(C)] // C/C++ read entity arrays directly: `{ uint32_t index, generation; }`
pub struct Entity {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl Entity {
    /// Packs the handle into 64 bits (for saving, or passing to C/C++).
    #[must_use]
    pub fn to_bits(self) -> u64 {
        (self.generation as u64) << 32 | self.index as u64
    }

    /// Inverse of [`to_bits`](Self::to_bits).
    #[must_use]
    pub fn from_bits(bits: u64) -> Self {
        Entity {
            index: bits as u32,
            generation: (bits >> 32) as u32,
        }
    }

    /// Slot number. Slots are reused after despawn; use the whole `Entity` as an id.
    ///
    /// ```
    /// use ponko_ecs::{Component, World};
    /// #[derive(Component)]
    /// struct Tag;
    /// let mut world = World::new();
    /// let e = world.spawn((Tag,));
    /// assert_eq!(e.index(), 0); // the first slot of a new world
    /// ```
    #[must_use]
    pub fn index(self) -> u32 {
        self.index
    }

    /// Whether [`World::spawn_derived`](crate::World::spawn_derived) made
    /// it: something made from other state, which no save, hash or
    /// arrangement holds.
    #[must_use]
    pub fn is_derived(self) -> bool {
        DERIVED.contains(&self.index)
    }
}

/// The indices of derived entities. No other entity ever gets one, so what
/// ids a simulation's spawns get doesn't depend on how many derived entities
/// a world has. Low, as tables by index are common; past what most games
/// have alive.
const DERIVED: std::ops::Range<u32> = 1 << 15..1 << 17;

/// `at`, or the end of [`DERIVED`] if one of the `n` indices from `at` on is
/// in it.
fn past_derived(at: u32, n: u32) -> u32 {
    if at < DERIVED.end && at.saturating_add(n) > DERIVED.start {
        DERIVED.end
    } else {
        at
    }
}

/// On every derived entity, so that none shares an archetype with others:
/// those keep their order whatever becomes of the derived ones.
#[derive(Clone, Copy)]
pub(crate) struct Derived;

impl crate::Component for Derived {
    fn __snapshot_clone() -> Option<crate::snapshot::CloneFn> {
        Some(crate::snapshot::clone_values::<Self>)
    }
}

/// Saved as its 64-bit id ([`Entity::to_bits`]), so components that refer
/// to entities can be saved and loaded (with the `serde` feature).
///
/// ```
/// use ponko_ecs::Entity;
///
/// let e = Entity::from_bits(5 | 2 << 32);
/// let json = serde_json::to_string(&e).unwrap();
/// assert_eq!(json, (5u64 | 2 << 32).to_string());
/// assert_eq!(serde_json::from_str::<Entity>(&json).unwrap(), e);
/// ```
#[cfg(feature = "serde")]
impl serde::Serialize for Entity {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match EntityNames::current(|names| names.write(*self)) {
            None | Some(Written::Id) => s.serialize_u64(self.to_bits()),
            Some(Written::Number(n)) => s.serialize_u64(n),
            Some(Written::Text(text)) => s.serialize_str(&text),
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Entity {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Named;
        impl serde::de::Visitor<'_> for Named {
            type Value = Entity;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an entity's id")
            }
            fn visit_u64<E: serde::de::Error>(self, id: u64) -> Result<Entity, E> {
                Ok(Entity::from_bits(id).remapped())
            }
            fn visit_i64<E: serde::de::Error>(self, id: i64) -> Result<Entity, E> {
                let id = u64::try_from(id).map_err(|_| E::invalid_value(serde::de::Unexpected::Signed(id), &self))?;
                self.visit_u64(id)
            }
            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Entity, E> {
                EntityNames::current(|names| names.read(name))
                    .flatten()
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Str(name), &self))
            }
        }
        // Says that it is an entity before the number: a format has no use
        // for it, but `ponko`'s schemas are made this way.
        struct Id;
        impl<'de> serde::de::Visitor<'de> for Id {
            type Value = Entity;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                Named.expecting(f)
            }
            fn visit_newtype_struct<D: serde::Deserializer<'de>>(self, d: D) -> Result<Entity, D::Error> {
                // Only files that name entities by text say what they hold;
                // the compact formats of the network don't.
                if EntityNames::current(|_| ()).is_some() {
                    return d.deserialize_any(Named);
                }
                <u64 as serde::Deserialize>::deserialize(d).map(|bits| Entity::from_bits(bits).remapped())
            }
        }
        d.deserialize_newtype_struct("Entity", Id)
    }
}

/// How entities are named in a file, while [`Entity::with_names`] runs: a
/// level calls part 3 of its entity 12 `"12/3"`, a prefab calls its
/// entities by the numbers it gave them. For the engine's scenes.
#[doc(hidden)]
#[derive(Debug, Clone, Default)]
pub struct EntityNames {
    /// By name; numbers as text.
    entities: std::collections::HashMap<String, Entity>,
    names: std::collections::HashMap<Entity, String>,
    /// Whether an entity with no name is written by its id even where that
    /// is somebody's name.
    #[cfg(feature = "serde")]
    plain: bool,
    /// Whether an entity with no name is nobody: a prefab's file.
    only: bool,
}

/// How [`EntityNames`] writes an entity.
#[cfg(feature = "serde")]
enum Written {
    /// By its own id: it has no name.
    Id,
    Number(u64),
    Text(String),
}

thread_local! {
    /// The names of the [`Entity::with_names`] calls running on this
    /// thread, innermost last.
    static NAMES: std::cell::RefCell<Vec<std::rc::Rc<EntityNames>>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl EntityNames {
    /// Names that are all ids of another world: every entity is written as a
    /// number.
    #[must_use]
    pub fn ids() -> Self {
        Self {
            #[cfg(feature = "serde")]
            plain: true,
            ..Self::default()
        }
    }

    /// From now on, who has no name is [`NOBODY`](Entity::NOBODY): a prefab
    /// is spawned where its numbers may be some unrelated entity's.
    pub fn only_these(&mut self) {
        self.only = true;
    }

    /// Calls `e` `name` from now on: a number (`"12"`) is written as one.
    pub fn insert(&mut self, name: impl Into<String>, e: Entity) {
        let name = name.into();
        self.entities.insert(name.clone(), e);
        self.names.insert(e, name);
    }

    /// The entity called `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Entity> {
        self.entities.get(name).copied()
    }

    /// The name of `e`.
    #[must_use]
    pub fn name(&self, e: Entity) -> Option<&str> {
        self.names.get(&e).map(String::as_str)
    }

    fn current<R>(f: impl FnOnce(&Self) -> R) -> Option<R> {
        let names = NAMES.with(|n| n.borrow().last().cloned())?;
        Some(f(&names))
    }

    #[cfg(feature = "serde")]
    fn write(&self, e: Entity) -> Written {
        match self.names.get(&e) {
            Some(name) => name
                .parse()
                .map_or_else(|_| Written::Text(name.clone()), Written::Number),
            None if self.only => Written::Number(Entity::NOBODY.to_bits()),
            // Its id could be somebody's name.
            None if !self.plain && self.entities.contains_key(&e.to_bits().to_string()) => {
                Written::Text(format!("#{}", e.to_bits()))
            }
            None => Written::Id,
        }
    }

    /// `"12/3"` as written; without such a part, the nearest entity above it
    /// (`12`), so what hung off a part that is gone stays with the rest.
    #[cfg(feature = "serde")]
    fn read(&self, name: &str) -> Option<Entity> {
        let unnamed = |id: &str| {
            let e = id.parse().ok().map(Entity::from_bits)?;
            Some(if self.only { Entity::NOBODY } else { e })
        };
        if let Some(id) = name.strip_prefix('#') {
            return unnamed(id);
        }
        let mut at = name;
        loop {
            if let Some(&e) = self.entities.get(at) {
                return Some(e);
            }
            match at.rsplit_once('/') {
                Some((above, _)) => at = above,
                None => return unnamed(at),
            }
        }
    }
}

thread_local! {
    /// The maps of the [`Entity::with_remap`] calls running on this thread,
    /// innermost last, each with what an id outside its map reads as (`None`:
    /// itself).
    static REMAPS: std::cell::RefCell<Vec<Remap>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The ids read since the running [`Entity::recording`] began.
    static READ: std::cell::RefCell<Option<Vec<Entity>>> = const { std::cell::RefCell::new(None) };
}

type Remap = (std::collections::HashMap<Entity, Entity>, Option<Entity>);

/// Pops the innermost remap, also when `f` panics.
struct PopRemap;
impl Drop for PopRemap {
    fn drop(&mut self) {
        REMAPS.with(|r| r.borrow_mut().pop());
    }
}

impl Entity {
    /// Runs `f` with the saved ids in `map` replaced by their values as
    /// entities are read: every `Entity` deserialized on this thread while
    /// `f` runs (with the `serde` feature), and every [`remapped`](Self::remapped)
    /// call, reads a key of `map` as its value. Others read as written.
    ///
    /// This is how copies of saved entities keep pointing at each other: a
    /// prefab's parts get new ids when spawned, and a component of one that
    /// names another (an attachment, a joint) must name the new one. Only
    /// values typed `Entity` change, so a number that happens to equal a saved
    /// id is left alone. Calls nest: inside, only the innermost map applies.
    ///
    /// ```
    /// use ponko_ecs::Entity;
    /// use std::collections::HashMap;
    ///
    /// let (saved, spawned) = (Entity::from_bits(3), Entity::from_bits(17));
    /// let map = HashMap::from([(saved, spawned)]);
    /// let read = Entity::with_remap(&map, || saved.remapped());
    /// assert_eq!(read, spawned);
    /// assert_eq!(saved.remapped(), saved, "outside, ids read as written");
    /// ```
    pub fn with_remap<R>(map: &std::collections::HashMap<Entity, Entity>, f: impl FnOnce() -> R) -> R {
        Self::remapping(map, None, f)
    }

    /// [`with_remap`](Self::with_remap), but an id `map` doesn't name reads
    /// as [`NOBODY`](Self::NOBODY). For the engine's prefabs.
    #[doc(hidden)]
    pub fn with_remap_only<R>(map: &std::collections::HashMap<Entity, Entity>, f: impl FnOnce() -> R) -> R {
        Self::remapping(map, Some(Self::NOBODY), f)
    }

    fn remapping<R>(
        map: &std::collections::HashMap<Entity, Entity>,
        others: Option<Entity>,
        f: impl FnOnce() -> R,
    ) -> R {
        REMAPS.with(|r| r.borrow_mut().push((map.clone(), others)));
        let _pop = PopRemap;
        f()
    }

    /// The id no entity ever has: never alive, and nothing is found by it.
    ///
    /// A reference in a prefab to an entity outside it reads as this in the
    /// spawned copies. Use it for a component's entity field that names
    /// nobody yet.
    pub const NOBODY: Entity = Entity {
        index: u32::MAX,
        generation: u32::MAX,
    };

    /// This id as the innermost running [`with_remap`](Self::with_remap)
    /// maps it; itself when none runs or its map doesn't name it.
    #[must_use]
    pub fn remapped(self) -> Entity {
        READ.with(|r| {
            if let Some(read) = r.borrow_mut().as_mut() {
                read.push(self);
            }
        });
        let named = EntityNames::current(|names| {
            let others = if names.only { Self::NOBODY } else { self };
            names.get(&self.to_bits().to_string()).unwrap_or(others)
        });
        if let Some(named) = named {
            return named;
        }
        REMAPS.with(|r| {
            let maps = r.borrow();
            let Some((map, others)) = maps.last() else { return self };
            map.get(&self).copied().or(*others).unwrap_or(self)
        })
    }

    /// Runs `f` with entities written as `names` calls them and read back
    /// from those names, on this thread. Inside, no
    /// [`with_remap`](Self::with_remap) from outside applies.
    #[doc(hidden)]
    pub fn with_names<R>(names: &std::rc::Rc<EntityNames>, f: impl FnOnce() -> R) -> R {
        /// Pops the innermost names, also when `f` panics.
        struct Pop;
        impl Drop for Pop {
            fn drop(&mut self) {
                NAMES.with(|n| n.borrow_mut().pop());
            }
        }
        NAMES.with(|n| n.borrow_mut().push(names.clone()));
        let _pop = Pop;
        f()
    }

    /// Runs `f`, and gives every id that was read as [`remapped`](Self::remapped)
    /// reads one meanwhile on this thread, as written. For the engine's world
    /// load; doesn't nest.
    #[doc(hidden)]
    pub fn recording<R>(f: impl FnOnce() -> R) -> (R, Vec<Entity>) {
        /// Stops recording, also when `f` panics.
        struct Stop;
        impl Drop for Stop {
            fn drop(&mut self) {
                READ.with(|r| r.borrow_mut().take());
            }
        }
        READ.with(|r| *r.borrow_mut() = Some(Vec::new()));
        let _stop = Stop;
        let out = f();
        (out, READ.with(|r| r.borrow_mut().take()).unwrap_or_default())
    }
}

impl fmt::Debug for Entity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Entity({}v{})", self.index, self.generation)
    }
}

#[derive(Copy, Clone)]
pub(crate) struct Location {
    pub(crate) archetype: u32,
    pub(crate) row: u32,
}

#[derive(Copy, Clone)]
struct Slot {
    /// Unused while the slot is reserved: the reserved id carries it.
    generation: u32,
    /// `archetype == DEAD` means the slot is free, `RESERVED` that it is
    /// set aside for command buffers or held by one.
    loc: Location,
}

const DEAD: u32 = u32::MAX;
const RESERVED: u32 = u32::MAX - 1;

const FREE_SLOT: Slot = Slot {
    generation: 0,
    loc: Location {
        archetype: DEAD,
        row: 0,
    },
};
const RESERVED_SLOT: Slot = Slot {
    generation: 0,
    loc: Location {
        archetype: RESERVED,
        row: 0,
    },
};

/// The part of a world's allocator that command buffers share
/// ([`World::commands`](crate::World::commands)): they take entity ids
/// from it while the world is borrowed elsewhere, also on other threads.
///
/// Ids come from two places. `pool` holds free slots the world set aside
/// for reservations (and ids whose spawn never happened, one generation
/// on); when it is empty, a reservation takes a never-used index from
/// `next`, which the world's own fresh allocations count up too. The world
/// tops `pool` up from its free list when a buffer that reserved is
/// applied, so a game that spawns and despawns through commands reuses its
/// slots instead of growing the slot table. Ids nobody takes for a while
/// go back to the world's free list ([`Entities::return_idle`]).
pub(crate) struct Reserve {
    /// The next index nobody has taken, shared with the world's fresh
    /// allocations.
    next: AtomicU32,
    pool: Mutex<Pool>,
}

struct Pool {
    /// Counts [`World::reset`](crate::World::reset)s: a reservation made
    /// before one belongs to the old numbering.
    epoch: u32,
    /// Taken from the end, so the start holds the ids that waited longest.
    ids: Vec<Entity>,
    /// Ids buffers took since the last [`Entities::return_idle`], less
    /// what they gave back unused.
    taken: usize,
    /// How many ids the pool keeps between frames: the most buffers took
    /// in one frame lately.
    want: usize,
    /// The most buffers took in one frame in the current window.
    peak: usize,
    /// `return_idle` calls in the current window, and how many make one.
    calls: u32,
    horizon: u32,
    /// A window lowered `want`, and no buffer took ids since.
    lowered: bool,
    /// The first buffer to take ids after the pool shrank ran out: it took
    /// never-used indices instead, so the window was too short.
    too_soon: bool,
}

/// How many [`World::return_idle_ids`](crate::World::return_idle_ids)
/// calls make one window: when buffers took fewer ids in every frame of a
/// window, the pool keeps fewer. It doubles each time a buffer then runs
/// out.
const FIRST_HORIZON: u32 = 2;

impl Pool {
    fn new(epoch: u32) -> Self {
        Pool {
            epoch,
            ids: Vec::new(),
            taken: 0,
            want: 0,
            peak: 0,
            calls: 0,
            horizon: FIRST_HORIZON,
            lowered: false,
            too_soon: false,
        }
    }
}

impl Reserve {
    fn new() -> Self {
        let reserve = Reserve {
            next: AtomicU32::new(0),
            pool: Mutex::new(Pool::new(0)),
        };
        // Some platforms allocate a mutex at its first lock: do it now, so
        // the per-frame `return_idle` never allocates.
        drop(reserve.pool());
        reserve
    }

    fn pool(&self) -> std::sync::MutexGuard<'_, Pool> {
        // The pool's state is valid after any panic (every change is one
        // push or pop), so a poisoned lock is still usable.
        self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Appends ids nobody else has or will get to `out`, under one lock,
    /// and returns the epoch they belong to and whether they are new
    /// indices: up to `pooled` from the pool, or `fresh` never-used indices
    /// if the pool is empty. They aren't alive until the world spawns them
    /// ([`Entities::claim`]); until then `get` doesn't find them. Ids not
    /// handed out go back with [`give_back`](Self::give_back).
    ///
    /// Taking several at once and giving the rest back hands out the same
    /// ids, in `out`'s order, as taking them one at a time: so which entity
    /// gets which id doesn't depend on how many buffers share the spawns
    /// (the scheduler gives each view system its own, and one at a time
    /// they share the game's).
    pub(crate) fn reserve_many(&self, pooled: u32, fresh: u32, out: &mut Vec<Entity>) -> (u32, bool) {
        let mut pool = self.pool();
        let from_pool = pool.ids.len().min(pooled as usize);
        // The first take after the pool shrank tells whether it shrank too soon.
        if std::mem::take(&mut pool.lowered) && from_pool == 0 {
            pool.too_soon = true;
        }
        if from_pool > 0 && from_pool == pool.ids.len() && out.is_empty() {
            // All of them: hand the whole list over (the pool keeps `out`'s
            // empty one, and its memory).
            std::mem::swap(&mut pool.ids, out);
            // In the order popping them one by one gives.
            out.reverse();
        } else if from_pool > 0 {
            let at = pool.ids.len() - from_pool;
            out.extend(pool.ids.drain(at..).rev());
        }
        let fresh = if from_pool == 0 { fresh } else { 0 };
        if fresh > 0 {
            // Under the lock, so a reset can't come between.
            let first = take_fresh(&self.next, fresh);
            out.extend((first..first + fresh).map(|index| Entity { index, generation: 0 }));
        }
        pool.taken = pool.taken.saturating_add(from_pool + fresh as usize);
        (pool.epoch, fresh > 0)
    }

    /// Returns ids reserved in `epoch` that were never handed out (the end
    /// of the last chunk; `fresh` if that was never-used indices), as if
    /// they had never been taken: never-used indices go back to the counter
    /// when nothing took any since; otherwise, and set-aside slots always,
    /// they go back to the pool, so the next one popped is the first of
    /// them. Ids from before a reset are forgotten.
    pub(crate) fn give_back(&self, ids: &[Entity], epoch: u32, fresh: bool) {
        let (Some(first), Some(last)) = (ids.first(), ids.last()) else {
            return;
        };
        let mut pool = self.pool();
        if pool.epoch != epoch {
            return;
        }
        pool.taken = pool.taken.saturating_sub(ids.len());
        if fresh
            && self
                .next
                .compare_exchange(last.index + 1, first.index, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            return;
        }
        pool.ids.extend(ids.iter().rev());
    }

    /// Takes `index` out of the pool if it waits there (no buffer holds
    /// it), with the generation its next entity gets. Slow (a scan), for
    /// restoring saved entities only.
    fn take_back(&self, index: u32) -> Option<u32> {
        let mut pool = self.pool();
        let at = pool.ids.iter().position(|e| e.index == index)?;
        Some(pool.ids.swap_remove(at).generation)
    }

    /// Gives back reserved ids, of `epoch`, whose spawns never happened.
    /// Their handles must stay dead, so each slot comes back one generation
    /// on (or is retired if that would wrap). Ids from before a reset are
    /// forgotten.
    pub(crate) fn release(&self, ids: &[Entity], epoch: u32) {
        if ids.is_empty() {
            return;
        }
        let mut pool = self.pool();
        if pool.epoch != epoch {
            return;
        }
        pool.ids.extend(ids.iter().filter_map(|e| {
            Some(Entity {
                index: e.index,
                generation: e.generation.checked_add(1)?,
            })
        }));
    }
}

/// Takes `n` never-used indices from `next`, none of them of a derived
/// entity; returns the first.
fn take_fresh(next: &AtomicU32, n: u32) -> u32 {
    let mut at = next.load(Ordering::Relaxed);
    loop {
        let first = past_derived(at, n);
        // `DEAD` and `RESERVED` are never indices.
        assert!(
            first.checked_add(n).is_some_and(|end| end < RESERVED),
            "too many entities; despawn unused entities or spawn fewer"
        );
        match next.compare_exchange_weak(at, first + n, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return first,
            Err(now) => at = now,
        }
    }
}

/// Moves up to `n` slots from the free list into `ids`, marked reserved.
fn fill(slots: &mut [Slot], free: &mut Vec<u32>, ids: &mut Vec<Entity>, mut n: usize) {
    ids.reserve(n.min(free.len()));
    while n > 0
        && let Some(index) = free.pop()
    {
        let slot = &mut slots[index as usize];
        // The free list can hold slots claimed since; skip those.
        if slot.loc.archetype == DEAD {
            ids.push(Entity {
                index,
                generation: slot.generation,
            });
            *slot = RESERVED_SLOT;
            n -= 1;
        }
    }
}

/// Room for one more in `v`, out of the way of the common path.
#[cold]
#[inline(never)]
fn grow<T>(v: &mut Vec<T>) {
    v.reserve(1);
}

/// Grows the table to `len` slots. The new indices are reserved (they
/// belong to command buffers) except the world's own, below `own_end`:
/// those become free slots.
#[cold]
fn grow_table(slots: &mut Vec<Slot>, free: &mut Vec<u32>, own_end: u32, len: usize) {
    let first = slots.len();
    if first >= len {
        return;
    }
    let own = (own_end as usize).clamp(first, len);
    slots.resize(own, FREE_SLOT);
    free.extend(first as u32..own as u32);
    slots.resize(len, RESERVED_SLOT);
}

/// How many never-used indices the world takes from the shared counter at
/// once for its own spawns, so a direct spawn touches nothing it shares
/// with command buffers.
const OWN_CHUNK: u32 = 256;

/// The ids of the command buffer being applied, for its spawn commands:
/// each takes the next one. See [`Entities::begin_apply`].
#[derive(Default)]
pub(crate) struct Applying {
    /// The ids the buffer handed out, in the order it recorded its spawns.
    ids: Vec<Entity>,
    /// How many spawn commands took theirs.
    next: usize,
    /// The ids before this index can't be spawned here: reserved before a
    /// reset, or (all of them) in another world.
    valid_from: usize,
    /// The ids before this index were reserved before a reset.
    stale: usize,
    /// The allocator epoch of the others.
    epoch: u32,
    /// The buffer belongs to another world.
    foreign: bool,
    /// The last id taken isn't placed yet: if its command fails, it must be
    /// given back.
    placing: bool,
    /// The buffer's allocator, to give back the ids whose spawns don't
    /// happen.
    reserve: Option<Arc<Reserve>>,
}

impl Applying {
    #[cold]
    #[track_caller]
    fn invalid(&self) -> ! {
        if self.foreign {
            panic!("commands tied to one world were applied to another; apply them to the world that made them");
        }
        panic!(
            "a spawn recorded before `World::reset` (or a load) can't be applied after it: its id means another entity now"
        );
    }

    pub(crate) fn new(ids: Vec<Entity>, stale: usize, epoch: u32, reserve: Option<Arc<Reserve>>) -> Self {
        Applying {
            ids,
            next: 0,
            valid_from: usize::MAX,
            stale,
            epoch,
            foreign: true,
            placing: false,
            reserve,
        }
    }

    /// Gives back the ids whose spawns didn't happen (those not taken, and
    /// the last one taken if it wasn't placed) and returns the list.
    pub(crate) fn finish(mut self) -> Vec<Entity> {
        let from = self.next - usize::from(self.placing);
        let from = from.max(self.stale);
        if let Some(reserve) = &self.reserve
            && from < self.ids.len()
        {
            reserve.release(&self.ids[from..], self.epoch);
        }
        std::mem::take(&mut self.ids)
    }
}

/// Which entities were despawned while someone looks: see
/// [`World::watch_despawns`](crate::World::watch_despawns).
#[derive(Default)]
pub(crate) struct Despawns {
    /// The watches alive. Nothing is noted while there are none.
    watches: AtomicU32,
    /// How often every id was forgotten ([`Entities::reset`]).
    resets: AtomicU32,
    gone: Mutex<HashSet<Entity>>,
}

impl Despawns {
    fn gone(&self) -> MutexGuard<'_, HashSet<Entity>> {
        self.gone.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cold]
    fn note(&self, e: Entity) {
        self.gone().insert(e);
    }
}

/// Tells of the entities despawned since it was made, without borrowing the
/// world: for the engine's iterators whose loop bodies change the world.
#[doc(hidden)]
pub struct DespawnWatch {
    shared: Arc<Despawns>,
    resets: u32,
}

impl DespawnWatch {
    /// Whether `e` was despawned since this watch was made.
    pub fn is_gone(&self, e: Entity) -> bool {
        self.shared.resets.load(Ordering::Relaxed) != self.resets || self.shared.gone().contains(&e)
    }
}

impl Drop for DespawnWatch {
    fn drop(&mut self) {
        if self.shared.watches.fetch_sub(1, Ordering::Relaxed) == 1 {
            // Keeps its memory for the next watch.
            self.shared.gone().clear();
        }
    }
}

/// The derived entities' own slots, from the start of [`DERIVED`] on.
#[derive(Default)]
struct Apart {
    slots: Vec<Slot>,
    /// Places in `slots`.
    free: Vec<u32>,
    alive: usize,
}

impl Clone for Apart {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            free: self.free.clone(),
            alive: self.alive,
        }
    }
    fn clone_from(&mut self, from: &Self) {
        self.slots.clone_from(&from.slots);
        self.free.clone_from(&from.free);
        self.alive = from.alive;
    }
}

impl Apart {
    fn alloc(&mut self) -> Entity {
        // The free list can hold slots that `alloc_at` claimed since; skip those.
        while let Some(at) = self.free.pop() {
            let slot = &self.slots[at as usize];
            if slot.loc.archetype == DEAD {
                self.alive += 1;
                return Entity {
                    index: DERIVED.start + at,
                    generation: slot.generation,
                };
            }
        }
        let index = DERIVED.start + self.slots.len() as u32;
        assert!(
            index < DERIVED.end,
            "too many derived entities (at most {}); despawn those out of use, or put several things in one",
            DERIVED.len()
        );
        self.slots.push(FREE_SLOT);
        self.alive += 1;
        Entity { index, generation: 0 }
    }

    /// As [`Entities::alloc_at`].
    fn alloc_at(&mut self, e: Entity) -> bool {
        let at = e.index - DERIVED.start;
        let first = self.slots.len() as u32;
        if at >= first {
            self.slots.resize(at as usize + 1, FREE_SLOT);
            self.free.extend(first..at);
        }
        let slot = &mut self.slots[at as usize];
        if slot.loc.archetype != DEAD || e.generation < slot.generation {
            return false;
        }
        slot.generation = e.generation;
        slot.loc = Location { archetype: 0, row: 0 };
        self.alive += 1;
        true
    }

    fn slot(&self, e: Entity) -> Option<&Slot> {
        self.slots.get(e.index.checked_sub(DERIVED.start)? as usize)
    }
}

pub(crate) struct Entities {
    slots: Vec<Slot>,
    free: Vec<u32>,
    alive: usize,
    /// Derived entities, which nothing above counts.
    apart: Apart,
    /// The world's own never-used indices, for its spawns, are
    /// `slots.len()..own_end`: a direct spawn only compares the table's
    /// length with this, and touches nothing shared with command buffers.
    own_end: u32,
    /// Shared with command buffers; see [`Reserve`].
    reserve: Arc<Reserve>,
    /// The world's copy of the pool's epoch, read without the lock.
    epoch: u32,
    /// The command buffer being applied.
    applying: Applying,
    /// For [`watch_despawns`](Self::watch_despawns), once someone asked.
    despawns: Option<Arc<Despawns>>,
}

impl Default for Entities {
    fn default() -> Self {
        Entities {
            slots: Vec::new(),
            free: Vec::new(),
            alive: 0,
            apart: Apart::default(),
            own_end: 0,
            reserve: Arc::new(Reserve::new()),
            epoch: 0,
            applying: Applying::default(),
            despawns: None,
        }
    }
}

impl Entities {
    /// The id of a new derived entity.
    pub(crate) fn alloc_derived(&mut self) -> Entity {
        self.apart.alloc()
    }

    /// The slot of `e`, which has one.
    #[inline]
    fn slot_mut(&mut self, e: Entity) -> &mut Slot {
        if e.is_derived() {
            &mut self.apart.slots[(e.index - DERIVED.start) as usize]
        } else {
            &mut self.slots[e.index as usize]
        }
    }

    pub(crate) fn alloc(&mut self) -> Entity {
        // The free list can hold slots that `alloc_at` claimed since; skip those.
        while let Some(index) = self.free.pop() {
            let slot = &self.slots[index as usize];
            if slot.loc.archetype == DEAD {
                self.alive += 1;
                return Entity {
                    index,
                    generation: slot.generation,
                };
            }
        }
        self.alloc_fresh()
    }

    /// The next never-used index, from the world's own range.
    #[inline]
    fn alloc_fresh(&mut self) -> Entity {
        if self.slots.len() >= self.own_end as usize {
            self.take_own_chunk();
        }
        let index = self.slots.len() as u32;
        if self.slots.len() == self.slots.capacity() {
            grow(&mut self.slots);
        }
        self.slots.push(FREE_SLOT);
        self.alive += 1;
        Entity { index, generation: 0 }
    }

    /// Takes the next never-used indices for the world. Command buffers
    /// may have taken those between the end of the table and them: they
    /// stay reserved.
    #[cold]
    #[inline(never)]
    fn take_own_chunk(&mut self) {
        let first = take_fresh(&self.reserve.next, OWN_CHUNK);
        self.grow_reserved(first as usize);
        self.own_end = first + OWN_CHUNK;
    }

    /// Grows the table to `len` slots; see [`grow_table`].
    fn grow_reserved(&mut self, len: usize) {
        grow_table(&mut self.slots, &mut self.free, self.own_end, len);
    }

    /// Claims exactly `e` (for restoring saved worlds). Fails if its slot is
    /// in use or held by a command buffer, or if `e` is older than the
    /// slot's generation (a handle that was despawned here must stay dead).
    /// A free slot the world set aside for command buffers is taken back.
    /// The caller must then place the entity with [`set`](Self::set) before
    /// anything reads it.
    pub(crate) fn alloc_at(&mut self, e: Entity) -> bool {
        let index = e.index as usize;
        // The highest index `take_fresh` hands out is `RESERVED - 2`.
        if e.index >= RESERVED - 1 {
            return false;
        }
        if e.is_derived() {
            return self.apart.alloc_at(e);
        }
        if (self.slots.len()..self.own_end as usize).contains(&index) {
            // The world's own never-used indices: those before `e` become
            // free slots.
            let first = self.slots.len() as u32;
            self.slots.resize(index + 1, FREE_SLOT);
            self.free.extend(first..e.index);
        } else if let next = self.reserve.next.fetch_max(e.index + 1, Ordering::Relaxed)
            && next <= e.index
        {
            // Take every never-used index up to `e` for the world.
            // Indices in between that buffers took stay reserved; the
            // world's new ones are free, `e` is claimed below.
            self.grow_reserved(next as usize);
            let first_new = self.slots.len() as u32;
            self.slots.resize(index + 1, FREE_SLOT);
            self.free
                .extend((first_new..e.index).filter(|index| !DERIVED.contains(index)));
            // Those between that are derived entities' stay out of use.
            for index in DERIVED.start.max(first_new)..DERIVED.end.min(e.index) {
                self.slots[index as usize] = RESERVED_SLOT;
            }
        } else if self.slots.get(index).is_none_or(|s| s.loc.archetype == RESERVED) {
            // Set aside for command buffers: free if it still waits in the
            // pool, taken if a buffer holds it.
            let Some(generation) = self.reserve.take_back(e.index) else {
                return false;
            };
            self.grow_reserved(index + 1);
            self.slots[index] = Slot {
                generation,
                loc: Location {
                    archetype: DEAD,
                    row: 0,
                },
            };
            // A free slot of the world's again, also if `e` is too old for
            // it below (`alloc` skips it if it is claimed here).
            self.free.push(e.index);
        }
        let slot = &mut self.slots[index];
        if slot.loc.archetype != DEAD || e.generation < slot.generation {
            return false;
        }
        // Mark it taken right away; `set` fills in the real location.
        slot.generation = e.generation;
        slot.loc = Location { archetype: 0, row: 0 };
        self.alive += 1;
        true
    }

    /// The allocator command buffers share.
    pub(crate) fn reserve(&self) -> &Arc<Reserve> {
        &self.reserve
    }

    /// Starts applying a command buffer: its spawn commands take their ids
    /// from `applying`, in order. Returns what an apply in progress had
    /// (a command may apply another buffer), for [`end_apply`](Self::end_apply).
    pub(crate) fn begin_apply(&mut self, mut applying: Applying) -> Applying {
        let ours = applying.reserve.as_ref().is_some_and(|r| Arc::ptr_eq(r, &self.reserve));
        applying.foreign = !ours;
        applying.valid_from = if ours && applying.epoch == self.epoch {
            applying.stale
        } else {
            usize::MAX
        };
        std::mem::replace(&mut self.applying, applying)
    }

    /// Ends the apply [`begin_apply`](Self::begin_apply) started, going
    /// back to `outer`.
    pub(crate) fn end_apply(&mut self, outer: Applying) -> Applying {
        std::mem::replace(&mut self.applying, outer)
    }

    /// The id of the next spawn command of the buffer being applied. The
    /// caller places it with [`claim`](Self::claim), then calls
    /// [`placed`](Self::placed), or gives it back with
    /// [`not_placed`](Self::not_placed).
    ///
    /// # Panics
    ///
    /// If the buffer belongs to another world, or reserved it before a
    /// reset.
    #[inline]
    pub(crate) fn take_applied(&mut self) -> Entity {
        let a = &mut self.applying;
        let i = a.next;
        a.next = i + 1;
        a.placing = true;
        if i < a.valid_from {
            self.applying.invalid();
        }
        self.applying.ids[i]
    }

    /// The id [`take_applied`](Self::take_applied) gave is placed.
    #[inline]
    pub(crate) fn placed(&mut self) {
        self.applying.placing = false;
    }

    /// The id [`take_applied`](Self::take_applied) gave won't be placed:
    /// give it back.
    pub(crate) fn not_placed(&mut self) {
        let a = &mut self.applying;
        a.placing = false;
        if let Some(reserve) = &a.reserve {
            reserve.release(&a.ids[a.next - 1..a.next], a.epoch);
        }
    }

    /// Makes reserved `e` the next entity to place, at its generation; the
    /// caller places it with [`set`](Self::set) right after.
    ///
    /// # Panics
    ///
    /// If `e` isn't reserved (nothing is changed then).
    #[inline]
    pub(crate) fn claim(&mut self, e: Entity) {
        let index = e.index as usize;
        if index >= self.slots.len() {
            // A fresh index a buffer took past the end of the table.
            assert!(
                e.index < self.reserve.next.load(Ordering::Relaxed),
                "entity {e:?} was never reserved in this world; reserve it in this world before spawning"
            );
            self.grow_reserved(index + 1);
        }
        let slot = &mut self.slots[index];
        assert!(
            slot.loc.archetype == RESERVED,
            "entity {e:?} isn't a reserved id of this world, or it was spawned already; reserve a fresh id"
        );
        slot.generation = e.generation;
        slot.loc = Location { archetype: 0, row: 0 };
        self.alive += 1;
    }

    /// Sets up to `n` free slots aside for command buffers, so their next
    /// `n` spawns reuse slots instead of growing the table. A buffer calls
    /// it at apply with what it handed out, so the pool keeps the size the
    /// buffers take from it; [`return_idle`](Self::return_idle) evens it
    /// out once per frame.
    pub(crate) fn refill(&mut self, n: u32) {
        let mut pool = self.reserve.pool();
        fill(&mut self.slots, &mut self.free, &mut pool.ids, n as usize);
    }

    /// Sizes the pool for the next frame: as many ids as buffers took in
    /// one frame lately, topped up from the free list or with the extra
    /// (those that waited longest) given back to it. "Lately" is a window
    /// of `horizon` calls; it doubles when a buffer runs out right after
    /// the pool shrank. Called once per frame; see
    /// [`World::return_idle_ids`](crate::World::return_idle_ids).
    pub(crate) fn return_idle(&mut self) {
        let mut pool = self.reserve.pool();
        let pool = &mut *pool;
        if pool.too_soon {
            pool.too_soon = false;
            pool.horizon = pool.horizon.saturating_mul(2);
        }
        let taken = std::mem::take(&mut pool.taken);
        pool.peak = pool.peak.max(taken);
        pool.want = pool.want.max(taken);
        pool.calls += 1;
        if pool.calls >= pool.horizon {
            if pool.peak < pool.want {
                pool.lowered = true;
                pool.want = pool.peak;
            }
            pool.peak = 0;
            pool.calls = 0;
        }
        if let Some(extra) = pool.ids.len().checked_sub(pool.want) {
            for e in pool.ids.drain(..extra) {
                // Pooled ids may lie past the end of the table (fresh
                // indices given back), and carry the slot's next generation.
                grow_table(&mut self.slots, &mut self.free, self.own_end, e.index as usize + 1);
                self.slots[e.index as usize] = Slot {
                    generation: e.generation,
                    loc: Location {
                        archetype: DEAD,
                        row: 0,
                    },
                };
                self.free.push(e.index);
            }
        } else {
            let missing = pool.want - pool.ids.len();
            fill(&mut self.slots, &mut self.free, &mut pool.ids, missing);
        }
    }

    pub(crate) fn free(&mut self, e: Entity) {
        if let Some(despawns) = &self.despawns
            && despawns.watches.load(Ordering::Relaxed) > 0
        {
            despawns.note(e);
        }
        let (slots, free, alive, at) = if e.is_derived() {
            let a = &mut self.apart;
            (&mut a.slots, &mut a.free, &mut a.alive, e.index - DERIVED.start)
        } else {
            (&mut self.slots, &mut self.free, &mut self.alive, e.index)
        };
        let slot = &mut slots[at as usize];
        slot.loc.archetype = DEAD;
        *alive -= 1;
        // A slot whose generation would wrap is retired, so old handles can never come back to life.
        if let Some(g) = slot.generation.checked_add(1) {
            slot.generation = g;
            if free.len() == free.capacity() {
                grow(free);
            }
            free.push(at);
        }
    }

    pub(crate) fn watch_despawns(&mut self) -> DespawnWatch {
        let shared = Arc::clone(self.despawns.get_or_insert_default());
        shared.watches.fetch_add(1, Ordering::Relaxed);
        let resets = shared.resets.load(Ordering::Relaxed);
        DespawnWatch { shared, resets }
    }

    /// Ids mean other entities from now on: to the watches there are, every
    /// entity is gone.
    fn forget_despawns(&mut self) {
        if let Some(despawns) = &self.despawns {
            despawns.resets.fetch_add(1, Ordering::Relaxed);
            despawns.gone().clear();
        }
    }

    /// Forgets every id, as a new allocator, but keeps sharing the same
    /// [`Reserve`] with existing command buffers: what they reserve from
    /// now on is valid here, what they reserved before is not (the epoch
    /// tells).
    pub(crate) fn reset(&mut self) {
        self.forget_despawns();
        self.own_end = 0;
        let mut pool = self.reserve.pool();
        *pool = Pool::new(pool.epoch.wrapping_add(1));
        // Under the lock: no reservation sees the old count afterwards.
        self.reserve.next.store(0, Ordering::Relaxed);
        self.epoch = pool.epoch;
        drop(pool);
        self.slots.clear();
        self.free.clear();
        self.alive = 0;
        self.apart.slots.clear();
        self.apart.free.clear();
        self.apart.alive = 0;
    }

    #[inline]
    pub(crate) fn get(&self, e: Entity) -> Option<Location> {
        // One compare rules out free and reserved slots alike: `RESERVED`
        // is `DEAD - 1`.
        let alive = |s: &Slot| s.generation == e.generation && s.loc.archetype < RESERVED;
        match self.slots.get(e.index as usize) {
            Some(s) if alive(s) => Some(s.loc),
            // A derived entity's index is never in use there.
            _ => self.apart.slot(e).filter(|s| alive(s)).map(|s| s.loc),
        }
    }

    #[inline]
    pub(crate) fn set(&mut self, e: Entity, loc: Location) {
        self.slot_mut(e).loc = loc;
    }

    #[inline]
    pub(crate) fn set_row(&mut self, e: Entity, row: usize) {
        self.slot_mut(e).loc.row = row as u32;
    }

    pub(crate) fn len(&self) -> usize {
        self.alive + self.apart.alive
    }

    /// How many aren't derived.
    pub(crate) fn len_shared(&self) -> usize {
        self.alive
    }

    /// Size of a table by index: one past the highest index ever handed out.
    pub(crate) fn slots(&self) -> usize {
        match self.apart.slots.len() {
            0 => self.slots.len(),
            n => self.slots.len().max(DERIVED.start as usize + n),
        }
    }

    /// Copies the allocator's state into `into`, reusing its memory: what
    /// [`restore_state`](Self::restore_state) needs to hand out the same
    /// ids afterwards as it would from here.
    pub(crate) fn save_state(&self, into: &mut EntitiesState) {
        into.slots.clone_from(&self.slots);
        into.free.clone_from(&self.free);
        into.alive = self.alive;
        into.apart.clone_from(&self.apart);
        into.own_end = self.own_end;
        let pool = self.reserve.pool();
        // Under the lock, as every other reader of the counter that matters.
        into.next = self.reserve.next.load(Ordering::Relaxed);
        into.pool_ids.clone_from(&pool.ids);
        into.pool = (
            pool.taken,
            pool.want,
            pool.peak,
            pool.calls,
            pool.horizon,
            pool.lowered,
            pool.too_soon,
        );
    }

    /// Makes the allocator what [`save_state`](Self::save_state) saved: the
    /// same entities alive, with the same generations, and the same ids for
    /// the next spawns, direct or through command buffers. Like a reset, it
    /// starts a new epoch: ids buffers reserved before can't be spawned after.
    pub(crate) fn restore_state(&mut self, from: &EntitiesState) {
        self.forget_despawns();
        let mut pool = self.reserve.pool();
        pool.epoch = pool.epoch.wrapping_add(1);
        self.epoch = pool.epoch;
        pool.ids.clone_from(&from.pool_ids);
        (
            pool.taken,
            pool.want,
            pool.peak,
            pool.calls,
            pool.horizon,
            pool.lowered,
            pool.too_soon,
        ) = from.pool;
        self.reserve.next.store(from.next, Ordering::Relaxed);
        drop(pool);
        self.slots.clone_from(&from.slots);
        self.free.clone_from(&from.free);
        self.alive = from.alive;
        self.apart.clone_from(&from.apart);
        self.own_end = from.own_end;
    }
}

/// A copy of an [`Entities`] allocator ([`Entities::save_state`]).
#[derive(Default)]
pub(crate) struct EntitiesState {
    slots: Vec<Slot>,
    free: Vec<u32>,
    alive: usize,
    apart: Apart,
    own_end: u32,
    next: u32,
    pool_ids: Vec<Entity>,
    /// The pool's sizing: taken, want, peak, calls, horizon, lowered, too soon.
    pool: (usize, usize, usize, u32, u32, bool, bool),
}

impl EntitiesState {
    /// Bytes this copy holds on the heap.
    pub(crate) fn heap_bytes(&self) -> usize {
        (self.slots.capacity() + self.apart.slots.capacity()) * std::mem::size_of::<Slot>()
            + (self.free.capacity() + self.apart.free.capacity()) * 4
            + self.pool_ids.capacity() * std::mem::size_of::<Entity>()
    }
}

/// What a slot of the entity table held when an arrangement was saved.
const ID_ALIVE: u8 = 0;
const ID_FREE: u8 = 1;
const ID_RESERVED: u8 = 2;

/// The entity allocator of another world, as
/// [`World::save_arrangement`](crate::World::save_arrangement) carries it:
/// every slot's generation and state, the free list, and the counter and
/// pool command buffers take ids from.
pub(crate) struct IdsState {
    /// (generation, `ID_ALIVE` / `ID_FREE` / `ID_RESERVED`) per slot.
    slots: Vec<(u32, u8)>,
    free: Vec<u32>,
    own_end: u32,
    next: u32,
    pool_ids: Vec<Entity>,
    pool: (usize, usize, usize, u32, u32, bool, bool),
}

impl Entities {
    /// Appends the allocator's state to `out`. Derived entities aren't in it.
    pub(crate) fn write_ids(&self, out: &mut crate::arrangement::Out<'_>) {
        out.u32(self.slots.len() as u32);
        let shared = |(index, _): &(usize, &Slot)| !DERIVED.contains(&(*index as u32));
        for (_, s) in self.slots.iter().enumerate().filter(shared) {
            let kind = match s.loc.archetype {
                DEAD => ID_FREE,
                RESERVED => ID_RESERVED,
                _ => ID_ALIVE,
            };
            out.u32(s.generation);
            out.u8(kind);
        }
        out.u32(self.free.len() as u32);
        for &i in &self.free {
            out.u32(i);
        }
        out.u32(self.own_end);
        let pool = self.reserve.pool();
        out.u32(self.reserve.next.load(Ordering::Relaxed));
        out.u32(pool.ids.len() as u32);
        for e in &pool.ids {
            out.u64(e.to_bits());
        }
        out.u64(pool.taken as u64);
        out.u64(pool.want as u64);
        out.u64(pool.peak as u64);
        out.u32(pool.calls);
        out.u32(pool.horizon);
        out.u8(u8::from(pool.lowered));
        out.u8(u8::from(pool.too_soon));
    }

    /// Reads what [`write_ids`](Self::write_ids) wrote. `None` if it
    /// doesn't fit together.
    pub(crate) fn read_ids(r: &mut crate::arrangement::In<'_>) -> Option<IdsState> {
        let n = r.u32()? as usize;
        if n >= RESERVED as usize - 1 {
            return None;
        }
        let mut slots = Vec::with_capacity(n.min(r.remaining() / 5));
        for index in 0..n {
            if DERIVED.contains(&(index as u32)) {
                slots.push((0, ID_RESERVED));
                continue;
            }
            let generation = r.u32()?;
            let kind = r.u8()?;
            if kind > ID_RESERVED {
                return None;
            }
            slots.push((generation, kind));
        }
        let count = r.u32()? as usize;
        let mut free = Vec::with_capacity(count.min(r.remaining() / 4));
        for _ in 0..count {
            let i = r.u32()?;
            // `alloc` takes free slots from this list: each must be one.
            if slots.get(i as usize)?.1 != ID_FREE {
                return None;
            }
            free.push(i);
        }
        let own_end = r.u32()?;
        let next = r.u32()?;
        // Fresh indices come from `next` on: never one the table has.
        if (next as usize) < n || own_end > next || next >= RESERVED - 1 {
            return None;
        }
        let count = r.u32()? as usize;
        let mut pool_ids = Vec::with_capacity(count.min(r.remaining() / 8));
        for _ in 0..count {
            let e = Entity::from_bits(r.u64()?);
            // Pooled ids lie in reserved slots, or past the table's end.
            let reserved = slots.get(e.index as usize).is_none_or(|s| s.1 == ID_RESERVED);
            if e.index >= next || !reserved || e.is_derived() {
                return None;
            }
            pool_ids.push(e);
        }
        let pool = (
            r.u64()? as usize,
            r.u64()? as usize,
            r.u64()? as usize,
            r.u32()?,
            r.u32()?,
            r.u8()? != 0,
            r.u8()? != 0,
        );
        Some(IdsState {
            slots,
            free,
            own_end,
            next,
            pool_ids,
            pool,
        })
    }

    /// Takes over the allocator of `from`, keeping the locations of the
    /// entities alive here: from now on spawns and command buffers get the
    /// ids they get in the world `from` was saved from. A slot alive there
    /// but not here (an entity the other world didn't share) is left free
    /// but off the free list, as its entity may still be despawned there.
    /// Derived entities here stay as they are.
    ///
    /// Checks that every entity alive here is alive in `from`, with the
    /// same generation: the one that isn't otherwise.
    pub(crate) fn check_ids(&self, from: &IdsState) -> Result<(), Entity> {
        for (index, s) in self.slots.iter().enumerate() {
            let theirs = from.slots.get(index).copied();
            if s.loc.archetype < RESERVED && theirs != Some((s.generation, ID_ALIVE)) {
                return Err(Entity {
                    index: index as u32,
                    generation: s.generation,
                });
            }
        }
        Ok(())
    }

    /// Takes over the allocator of `from` after [`check_ids`](Self::check_ids)
    /// passed.
    pub(crate) fn restore_ids(&mut self, from: &IdsState) {
        let alive_here = |s: &Slot| s.loc.archetype < RESERVED;
        let mut slots = Vec::with_capacity(from.slots.len());
        let mut alive = 0;
        for (index, &(generation, kind)) in from.slots.iter().enumerate() {
            let here = self.slots.get(index).filter(|s| alive_here(s));
            slots.push(match (kind, here) {
                (ID_ALIVE, Some(&slot)) => {
                    alive += 1;
                    slot
                }
                (ID_RESERVED, _) => RESERVED_SLOT,
                _ => Slot {
                    generation,
                    loc: Location {
                        archetype: DEAD,
                        row: 0,
                    },
                },
            });
        }
        let mut pool = self.reserve.pool();
        // Command buffers recorded before can't spawn after.
        pool.epoch = pool.epoch.wrapping_add(1);
        self.epoch = pool.epoch;
        pool.ids.clone_from(&from.pool_ids);
        (
            pool.taken,
            pool.want,
            pool.peak,
            pool.calls,
            pool.horizon,
            pool.lowered,
            pool.too_soon,
        ) = from.pool;
        self.reserve.next.store(from.next, Ordering::Relaxed);
        drop(pool);
        self.slots = slots;
        self.free.clone_from(&from.free);
        self.alive = alive;
        self.own_end = from.own_end;
    }
}
