//! The ids inside handles: which slot of a table a handle names, how a freed
//! slot is given out again under a new id, and which ids are live.

/// Which ids of one kind were made, and which of those were freed. Ids
/// index a byte each, so a kind made a million times costs a megabyte.
#[derive(Debug, Default)]
pub struct LiveSet {
    state: Vec<u8>,
    live: usize,
}

const MADE: u8 = 1;
const FREED: u8 = 2;

impl LiveSet {
    /// Marks `id` made and live (once: a freed id stays freed).
    pub fn insert(&mut self, id: u32) {
        let i = id as usize;
        if i >= self.state.len() {
            self.state.resize(i + 1, 0);
        }
        if self.state[i] == 0 {
            self.state[i] = MADE;
            self.live += 1;
        }
    }

    /// Whether `id` was made and not freed.
    pub fn contains(&self, id: u32) -> bool {
        self.state.get(id as usize) == Some(&MADE)
    }

    /// Whether `id` was made, freed or not.
    pub fn was_made(&self, id: u32) -> bool {
        self.state.get(id as usize).is_some_and(|&s| s != 0)
    }

    /// Marks `id` freed; true if it was live.
    pub fn remove(&mut self, id: u32) -> bool {
        match self.state.get_mut(id as usize) {
            Some(s) if *s == MADE => {
                *s = FREED;
                self.live -= 1;
                true
            }
            _ => false,
        }
    }

    /// How many are live.
    pub fn len(&self) -> usize {
        self.live
    }

    /// Whether none is live.
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
}

/// Which ids of a kind that reuses freed slots ([`SlotIds`]: textures and
/// sounds) are live. It keeps one entry per slot, not per id, so a kind
/// made and freed a million times in one slot costs one entry.
#[derive(Debug, Default)]
pub struct SlotLiveSet {
    /// Per slot: the id it was last given out as, and whether that id is
    /// live. A slot never given out has no entry (or `None`).
    slots: Vec<Option<(u32, bool)>>,
    live: usize,
}

impl SlotLiveSet {
    /// Marks `id` made and live. An id older than its slot's current one,
    /// or one already freed, stays dead.
    pub fn insert(&mut self, id: u32) {
        let slot = (id & INDEX_MASK) as usize;
        if slot >= self.slots.len() {
            self.slots.resize(slot + 1, None);
        }
        match self.slots[slot] {
            Some((current, _)) if id >> INDEX_BITS <= current >> INDEX_BITS => {}
            Some((_, true)) => self.slots[slot] = Some((id, true)),
            _ => {
                self.slots[slot] = Some((id, true));
                self.live += 1;
            }
        }
    }

    /// Whether `id` was made and not freed.
    pub fn contains(&self, id: u32) -> bool {
        self.slots.get((id & INDEX_MASK) as usize) == Some(&Some((id, true)))
    }

    /// Whether `id` was made, freed or not: its slot was given out under
    /// its generation or a later one.
    pub fn was_made(&self, id: u32) -> bool {
        self.slots
            .get((id & INDEX_MASK) as usize)
            .copied()
            .flatten()
            .is_some_and(|(current, _)| id >> INDEX_BITS <= current >> INDEX_BITS)
    }

    /// Marks `id` freed; true if it was live (the caller then lets its
    /// slot be given out again).
    pub fn remove(&mut self, id: u32) -> bool {
        match self.slots.get_mut((id & INDEX_MASK) as usize) {
            Some(Some((current, live))) if *current == id && *live => {
                *live = false;
                self.live -= 1;
                true
            }
            _ => false,
        }
    }

    /// How many are live.
    pub fn len(&self) -> usize {
        self.live
    }

    /// Whether none is live.
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// The live ids, in slot order.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.iter().filter_map(|s| match s {
            Some((id, true)) => Some(*id),
            _ => None,
        })
    }

    /// Slots it keeps an entry for.
    pub fn slots(&self) -> usize {
        self.slots.len()
    }
}

/// [`SlotIds`] for a kind whose table holds nothing per slot (a headless
/// run's textures, the silent audio backend's sounds): the ids, and how
/// many slots were ever given out.
#[derive(Debug)]
pub struct SlotCounter {
    ids: SlotIds,
    slots: usize,
}

impl SlotCounter {
    /// Counting slots from `first` (the ones below it are never given out).
    pub const fn starting_at(first: usize) -> Self {
        Self {
            ids: SlotIds {
                ids: Vec::new(),
                free: Vec::new(),
            },
            slots: first,
        }
    }

    /// The id for a new resource (see [`SlotIds::make`]).
    pub fn make(&mut self, what: &str) -> u32 {
        let id = self.ids.make(self.slots, what);
        if (id & INDEX_MASK) as usize == self.slots {
            self.slots += 1;
        }
        id
    }

    /// The next id without consuming it.
    pub fn next(&self, what: &str) -> u32 {
        self.ids.next(self.slots, what)
    }

    /// Lets freed `id`'s slot be given out again (see [`SlotIds::release`]).
    pub fn release(&mut self, id: u32) {
        self.ids.release(id);
    }

    /// Slots given out so far, live, freed or retired.
    pub fn slots(&self) -> usize {
        self.slots
    }
}

impl Default for SlotCounter {
    fn default() -> Self {
        Self::starting_at(0)
    }
}

/// Bits of a [`SlotIds`] id that name its slot in the kind's tables; the
/// bits above count how often the slot was given out before. 20 bits allow
/// about a million slots at once, far more meshes or buffers than a GPU
/// holds; the 12 bits above let one slot be given out 4095 times before it
/// is retired, so a slot that streaming hammers costs one table entry per
/// 4095 makes instead of one per make.
pub const INDEX_BITS: u32 = 20;
/// The slot bits of a [`SlotIds`] id (see [`INDEX_BITS`]).
pub const INDEX_MASK: u32 = (1 << INDEX_BITS) - 1;
/// Writes a slot already in the table or appends the next one.
pub fn write_slot<T>(table: &mut Vec<T>, slot: u32, value: T) {
    let index = slot as usize;
    if index == table.len() {
        table.push(value);
    } else {
        table[index] = value;
    }
}

/// The last generation, never given out: `NONE` (`u32::MAX`) and the
/// engine's other sentinel ids (`u32::MAX - 1`, ...) have it.
const LAST_GENERATION: u32 = u32::MAX >> INDEX_BITS;

/// The one id scheme for handle kinds whose tables reuse freed slots
/// (textures, sounds, meshes, GPU buffers, collision meshes): the id each slot was last given
/// out as, and the freed ones waiting to be given out again. An id is its
/// slot in the low [`INDEX_BITS`] and its generation above; a freed slot is
/// given out again under the next generation, so a handle kept past `free`
/// never names the next resource in its slot. A slot whose generations are
/// used up is retired instead of wrapping: no id is ever given out twice.
///
/// Whether an id is live is the kind's own table's business (a mesh's
/// bounds, a buffer's length); this only maps ids to slots.
#[derive(Debug, Default)]
pub struct SlotIds {
    /// The id each slot was last given out as; shorter than the kind's
    /// table while its last slots are on their first id (a missing entry
    /// is the slot's own number, generation 0).
    ids: Vec<u32>,
    /// Freed ids whose slots are given out next (under a new generation).
    free: Vec<u32>,
}

impl SlotIds {
    /// The id for a new resource: a freed slot under its next generation,
    /// or else slot `len` (the kind's table length: the caller adds the
    /// slot). Panics when every slot is taken, live or retired. The last
    /// slot is never given out: it is `NONE`'s, so code that reads a
    /// handle's slot without checking it never lands on a real resource.
    pub fn make(&mut self, len: usize, what: &str) -> u32 {
        let id = self.next(len, what);
        self.free.pop();
        self.set(id);
        id
    }

    /// The next id, without taking its slot. A fallible creation reserves
    /// the id only after the resource was built successfully.
    fn next(&self, len: usize, what: &str) -> u32 {
        match self.free.last() {
            Some(&freed) => freed + (1 << INDEX_BITS),
            None => {
                assert!(
                    len < INDEX_MASK as usize,
                    "ponko: no {what} slot left: all {} are live or retired",
                    INDEX_MASK
                );
                len as u32
            }
        }
    }

    /// Gives `id` out again as it is (a resident mesh reloaded under the
    /// handle it had before it was evicted; see [`keep`](Self::keep)).
    pub fn remake(&mut self, id: u32) {
        self.set(id);
    }

    /// Records that `id`'s slot is given out as `id`.
    fn set(&mut self, id: u32) {
        let slot = (id & INDEX_MASK) as usize;
        while self.ids.len() <= slot {
            self.ids.push(self.ids.len() as u32);
        }
        self.ids[slot] = id;
    }

    /// The slot of `id` if `id` is the id its slot was last given out as
    /// (live or freed); `None` for a stale id or `NONE`. The caller checks
    /// the slot is within its table.
    #[inline]
    pub fn slot(&self, id: u32) -> Option<usize> {
        let slot = id & INDEX_MASK;
        (self.ids.get(slot as usize).copied().unwrap_or(slot) == id).then_some(slot as usize)
    }

    /// The id `slot` was last given out as.
    #[inline]
    pub fn id_in(&self, slot: usize) -> u32 {
        self.ids.get(slot).copied().unwrap_or(slot as u32)
    }

    /// Lets the slot of freed `id` be given out again, unless its
    /// generations are used up: then the slot is retired.
    pub fn release(&mut self, id: u32) {
        if (id >> INDEX_BITS) + 1 < LAST_GENERATION {
            self.free.push(id);
        }
    }

    /// Takes freed `id` back out of the pool, so its slot is kept for
    /// [`remake`](Self::remake); false if it wasn't there (retired).
    pub fn keep(&mut self, id: u32) -> bool {
        match self.free.iter().rposition(|&f| f == id) {
            Some(i) => {
                self.free.swap_remove(i);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_freed_id_stays_freed() {
        let mut set = LiveSet::default();
        set.insert(3);
        assert!(set.contains(3) && set.was_made(3) && !set.was_made(2));
        assert_eq!(set.len(), 1);
        assert!(set.remove(3));
        assert!(!set.remove(3));
        set.insert(3);
        assert!(!set.contains(3) && set.was_made(3));
        assert_eq!(set.len(), 0);
    }

    #[test]
    fn a_slot_live_set_tracks_the_current_id_of_each_slot() {
        let mut set = SlotLiveSet::default();
        let (a, b) = (0, 1 << INDEX_BITS); // slot 0, generations 0 and 1
        set.insert(a);
        assert!(set.contains(a) && set.was_made(a) && !set.was_made(b));
        assert!(set.remove(a) && !set.remove(a));
        set.insert(a);
        assert!(!set.contains(a), "a freed id stays freed");
        set.insert(b);
        assert!(set.contains(b) && !set.contains(a));
        assert!(set.was_made(a) && set.was_made(b), "the older id was made too");
        assert!(!set.remove(a), "freeing the stale id leaves the new one alone");
        assert_eq!((set.len(), set.slots()), (1, 1));
        assert_eq!(set.ids().collect::<Vec<_>>(), [b]);
        assert!(!set.contains(u32::MAX) && !set.was_made(u32::MAX));
    }

    /// One kind's table as the engine keeps one: `make`, then add the slot.
    fn make(ids: &mut SlotIds, table: &mut usize) -> u32 {
        let id = ids.make(*table, "test");
        if (id & INDEX_MASK) as usize == *table {
            *table += 1;
        }
        id
    }

    #[test]
    fn a_freed_slot_comes_back_under_its_next_generation() {
        let (mut ids, mut table) = (SlotIds::default(), 0);
        let a = make(&mut ids, &mut table);
        let b = make(&mut ids, &mut table);
        assert_eq!((a, b), (0, 1));
        ids.release(a);
        let c = make(&mut ids, &mut table);
        assert_eq!((c & INDEX_MASK, c >> INDEX_BITS), (0, 1));
        assert_eq!(ids.slot(c), Some(0));
        assert_eq!(ids.slot(a), None, "the old id is stale");
        assert_eq!((ids.id_in(0), table), (c, 2));
    }

    /// A slot hammered by streaming is given out 4095 times, then retired:
    /// no id repeats, and none has the generation `NONE` and the engine's
    /// other sentinels use.
    #[test]
    fn a_slot_is_retired_instead_of_wrapping() {
        let (mut ids, mut table) = (SlotIds::default(), 0);
        let mut seen = std::collections::HashSet::new();
        for i in 0..10_000 {
            let id = make(&mut ids, &mut table);
            assert!(seen.insert(id), "{id:#x} given out twice");
            assert_ne!(id >> INDEX_BITS, LAST_GENERATION, "made {i}");
            ids.release(id);
        }
        // 4095 makes per slot: 10 000 makes took three slots.
        assert_eq!(table, 3);
        for sentinel in [u32::MAX, u32::MAX - 1, u32::MAX - 2] {
            assert_eq!(ids.slot(sentinel), None);
        }
    }

    #[test]
    fn the_none_slot_is_never_given_out() {
        let mut ids = SlotIds::default();
        let last = INDEX_MASK - 1;
        assert_eq!(ids.make(last as usize, "mesh"), last, "the last slot there is");
        let none = u32::MAX;
        assert_eq!(none & INDEX_MASK, INDEX_MASK, "NONE's slot");
        let next = std::panic::catch_unwind(move || ids.make(INDEX_MASK as usize, "mesh"));
        let message = *next.expect_err("NONE's slot given out").downcast::<String>().unwrap();
        assert!(message.contains("no mesh slot left"), "{message}");
    }

    #[test]
    fn a_kept_id_is_given_out_again_as_it_was() {
        let (mut ids, mut table) = (SlotIds::default(), 0);
        let a = make(&mut ids, &mut table);
        ids.release(a);
        assert!(ids.keep(a), "taken out of the pool");
        let b = make(&mut ids, &mut table);
        assert_eq!(b & INDEX_MASK, 1, "a new slot: the kept one waits");
        ids.remake(a);
        assert_eq!(ids.slot(a), Some(0));
        // A retired slot's last id can be kept and remade too.
        let mut last = b;
        while (last >> INDEX_BITS) + 1 < LAST_GENERATION {
            ids.release(last);
            last = make(&mut ids, &mut table);
        }
        ids.release(last);
        assert!(!ids.keep(last), "retired: not in the pool");
        ids.remake(last);
        assert_eq!(ids.slot(last), Some(1));
    }
}
