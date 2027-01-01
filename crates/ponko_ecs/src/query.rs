//! Queries: loop over every entity that has a set of components.

use std::marker::PhantomData;

use crate::bundle::Component;
use crate::change::{self, Clock, RowFilter, Tick};
use crate::entity::Entity;
use crate::seal::Seal;
use crate::storage::{Archetype, ComponentId};
use crate::view::SharedFilters;
use crate::world::World;

mod cache;
pub(crate) use cache::{MatchCache, signature};
pub use cache::{QueryCache, QueryCachePolicy, QueryCacheStats};
mod dynamic;
pub use dynamic::{CompiledFilter, DynFilter, FilterError, FilterShape, FilterTree, MAX_FILTER_DEPTH, compile_tree};

/// What a query fetches per entity: `&T`, `&mut T`, `Option<&T>`,
/// `Option<&mut T>`, [`Entity`], or a tuple of those (up to 12; nest tuples
/// for more).
///
/// Fetching `&mut T` (or `Option<&mut T>`) counts as a change of `T` for
/// every entity the query visits, written or not: see
/// [change detection](World::track_changes).
///
/// Implemented by this crate only: the trait is sealed, so the contract
/// below is one this crate keeps, not one callers can be asked to keep.
///
/// # Safety
/// `state`/`fetch` may only create references into columns listed by `access`,
/// with the mutability listed there. `state` returns `Some` exactly when the
/// archetype has every component that `access` reports as required.
///
/// `fetch` must be callable from several threads at once for different rows
/// of one archetype, each with a copy of the same `State`, and the items it
/// returns must be usable on the thread that fetched them: the parallel
/// loops ([`Query::par_for_each`]) and views that share a world
/// ([`ViewGroup`](crate::ViewGroup)) do exactly that. The implementations
/// here only make `&T` and `&mut T` to [`Component`]s, which are
/// `Send + Sync`, and copy [`Entity`] ids.
#[diagnostic::on_unimplemented(
    message = "a query can't read `{Self}`",
    label = "not something a query reads",
    note = "a query reads `&T`, `&mut T` and `Option<&T>` of components, `Entity`, and tuples of these",
    note = "`With<T>` and `Without<T>` go into a filter: `world.query::<(Entity, &T)>().filter::<Without<U>>()`"
)]
pub unsafe trait QueryData {
    #[doc(hidden)]
    const SEAL: Seal;
    /// What the loop body receives.
    type Item<'a>;
    /// Parallel queries read the ids from every worker thread.
    #[doc(hidden)]
    type Ids: Copy + Send + Sync;
    #[doc(hidden)]
    type State: Copy;
    #[doc(hidden)]
    fn ids(world: &mut World) -> Self::Ids;
    /// The ids without registering anything: `None` if a component isn't
    /// registered yet, or if this query data doesn't support shared lookup
    /// (what [`WorldView`](crate::WorldView) queries need).
    #[doc(hidden)]
    fn ids_in(world: &World) -> Option<Self::Ids> {
        let _ = world;
        None
    }
    /// Reports `(component, mutable, required)` for each component touched.
    #[doc(hidden)]
    fn access(ids: &Self::Ids, f: &mut impl FnMut(ComponentId, bool, bool));
    #[doc(hidden)]
    fn state(arch: &Archetype, ids: &Self::Ids) -> Option<Self::State>;
    /// Builds state using column numbers for this archetype. The lookup
    /// must identify the requested component in this archetype.
    #[doc(hidden)]
    fn state_with_columns(
        arch: &Archetype,
        ids: &Self::Ids,
        column: &mut impl FnMut(ComponentId) -> Option<usize>,
    ) -> Option<Self::State> {
        let _ = column;
        Self::state(arch, ids)
    }
    #[doc(hidden)]
    unsafe fn fetch<'a>(state: Self::State, row: usize) -> Self::Item<'a>;
    /// Whether this names the component that disables: such a query sees
    /// disabled entities.
    #[doc(hidden)]
    const DISABLED: bool = false;
    /// How many `Option` fetches this has. Loops split on which of their
    /// components an archetype has ([`for_rows`]), so that rows don't test it.
    #[doc(hidden)]
    const OPTIONS: u32 = 0;
    /// One bit per `Option` fetch, in order (bit 0 the first): set if the
    /// archetype `state` was made for has its component.
    #[doc(hidden)]
    #[inline(always)]
    fn present(state: &Self::State) -> u32 {
        let _ = state;
        0
    }
    /// [`fetch`](Self::fetch), with whether each `Option` fetch here has its
    /// component known at compile time: bit `bit + i` of `PRESENT` for the
    /// `i`th one.
    ///
    /// # Safety
    /// As for `fetch`, and those bits of `PRESENT` are the ones
    /// [`present`](Self::present) gives for `state`.
    #[doc(hidden)]
    #[inline(always)]
    unsafe fn fetch_split<'a, const PRESENT: u32>(state: Self::State, row: usize, bit: u32) -> Self::Item<'a> {
        let _ = bit;
        unsafe { Self::fetch(state, row) }
    }
}

/// Calls `f` with the items of rows `rows` of the archetype `state` was made
/// for. A query with one to four `Option` fetches gets one loop for each
/// combination of the components the archetype may have, picked once here:
/// no row tests whether the archetype has them, so the loop compiles (and
/// vectorizes) like that of a query without `Option`s: two `Option`s a
/// closure combines cost 2.8 instructions per entity, none 2.0. With three
/// or four, that is 8 or 16 copies of the loop, measured worth it: 3.1 and
/// 3.3 instructions per entity against 24 and 28 testing each row, for 2-6
/// KB more code per loop (`crates/ponko_bench/ECS.md`). The copies stay
/// apart only because `fetch_split` tells LLVM a present column isn't null
/// (#196).
///
/// # Safety
/// As for [`QueryData::fetch`], for every row in `rows`.
#[inline(always)]
pub(crate) unsafe fn for_rows<'a, Q: QueryData>(
    state: Q::State,
    rows: std::ops::Range<usize>,
    f: &mut impl FnMut(Q::Item<'a>),
) {
    // SAFETY: the caller's contract.
    unsafe { for_rows_at::<Q>(state, rows, &mut |_, item| f(item)) }
}

/// [`for_rows`], also passing each row's index: what the parallel loops
/// use to give each entity its position in the query.
///
/// # Safety
/// As for [`QueryData::fetch`], for every row in `rows`.
#[inline(always)]
pub(crate) unsafe fn for_rows_at<'a, Q: QueryData>(
    state: Q::State,
    rows: std::ops::Range<usize>,
    f: &mut impl FnMut(usize, Q::Item<'a>),
) {
    macro_rules! split {
        ($($present:literal)* ; $last:literal) => {
            // `present` sets only the low `Q::OPTIONS` bits: `$last` is
            // the one value left.
            match Q::present(&state) {
                $($present => {
                    for row in rows {
                        // SAFETY: the caller's contract; `$present` is what
                        // `present` gave for `state`.
                        f(row, unsafe { Q::fetch_split::<$present>(state, row, 0) });
                    }
                })*
                _ => {
                    for row in rows {
                        // SAFETY: as above, for the last combination.
                        f(row, unsafe { Q::fetch_split::<$last>(state, row, 0) });
                    }
                }
            }
        };
    }
    match Q::OPTIONS {
        1 => split!(0; 1),
        2 => split!(0 1 2; 3),
        3 => split!(0 1 2 3 4 5 6; 7),
        4 => split!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14; 15),
        // None, or so many (32 loops and more) that a loop for each would
        // cost more code than the tests it saves.
        _ => {
            for row in rows {
                // SAFETY: the caller's contract.
                f(row, unsafe { Q::fetch(state, row) });
            }
        }
    }
}

unsafe impl<T: Component> QueryData for &T {
    const SEAL: Seal = Seal;
    const DISABLED: bool = T::__DISABLES;
    type Item<'a> = &'a T;
    type Ids = ComponentId;
    type State = *const T;
    fn ids(world: &mut World) -> ComponentId {
        world.register::<T>()
    }
    fn ids_in(world: &World) -> Option<ComponentId> {
        world.component_id::<T>()
    }
    fn access(id: &ComponentId, f: &mut impl FnMut(ComponentId, bool, bool)) {
        f(*id, false, true)
    }
    #[inline]
    fn state(arch: &Archetype, id: &ComponentId) -> Option<*const T> {
        arch.column_base(*id).map(|p| p as *const T)
    }
    #[inline]
    fn state_with_columns(
        arch: &Archetype,
        id: &ComponentId,
        column: &mut impl FnMut(ComponentId) -> Option<usize>,
    ) -> Option<*const T> {
        column(*id)
            .and_then(|index| arch.column_base_at(index))
            .map(<*mut u8>::cast_const)
            .map(<*const u8>::cast::<T>)
    }
    #[inline(always)]
    unsafe fn fetch<'a>(state: *const T, row: usize) -> &'a T {
        unsafe { &*state.add(row) }
    }
}

unsafe impl<T: Component> QueryData for &mut T {
    const SEAL: Seal = Seal;
    const DISABLED: bool = T::__DISABLES;
    type Item<'a> = &'a mut T;
    type Ids = ComponentId;
    type State = *mut T;
    fn ids(world: &mut World) -> ComponentId {
        world.register::<T>()
    }
    fn ids_in(world: &World) -> Option<ComponentId> {
        world.component_id::<T>()
    }
    fn access(id: &ComponentId, f: &mut impl FnMut(ComponentId, bool, bool)) {
        f(*id, true, true)
    }
    #[inline]
    fn state(arch: &Archetype, id: &ComponentId) -> Option<*mut T> {
        arch.column_base(*id).map(|p| p as *mut T)
    }
    #[inline]
    fn state_with_columns(
        arch: &Archetype,
        id: &ComponentId,
        column: &mut impl FnMut(ComponentId) -> Option<usize>,
    ) -> Option<*mut T> {
        column(*id)
            .and_then(|index| arch.column_base_at(index))
            .map(<*mut u8>::cast::<T>)
    }
    #[inline(always)]
    unsafe fn fetch<'a>(state: *mut T, row: usize) -> &'a mut T {
        unsafe { &mut *state.add(row) }
    }
}

unsafe impl<T: Component> QueryData for Option<&T> {
    const SEAL: Seal = Seal;
    const DISABLED: bool = T::__DISABLES;
    type Item<'a> = Option<&'a T>;
    type Ids = ComponentId;
    type State = Option<*const T>;
    fn ids(world: &mut World) -> ComponentId {
        world.register::<T>()
    }
    fn ids_in(world: &World) -> Option<ComponentId> {
        world.component_id::<T>()
    }
    fn access(id: &ComponentId, f: &mut impl FnMut(ComponentId, bool, bool)) {
        f(*id, false, false)
    }
    #[inline]
    fn state(arch: &Archetype, id: &ComponentId) -> Option<Option<*const T>> {
        Some(arch.column_base(*id).map(|p| p as *const T))
    }
    #[inline]
    fn state_with_columns(
        arch: &Archetype,
        id: &ComponentId,
        column: &mut impl FnMut(ComponentId) -> Option<usize>,
    ) -> Option<Option<*const T>> {
        Some(
            column(*id)
                .and_then(|index| arch.column_base_at(index))
                .map(<*mut u8>::cast_const)
                .map(<*const u8>::cast::<T>),
        )
    }
    #[inline(always)]
    unsafe fn fetch<'a>(state: Option<*const T>, row: usize) -> Option<&'a T> {
        state.map(|p| unsafe { &*p.add(row) })
    }
    const OPTIONS: u32 = 1;
    #[inline(always)]
    fn present(state: &Option<*const T>) -> u32 {
        state.is_some() as u32
    }
    #[inline(always)]
    unsafe fn fetch_split<'a, const PRESENT: u32>(state: Option<*const T>, row: usize, bit: u32) -> Option<&'a T> {
        if PRESENT.checked_shr(bit).unwrap_or(0) & 1 != 0 {
            // SAFETY: the caller's contract: the bit is set, so the
            // archetype has the column and `state` is `Some`, a column's
            // base, which is never null. Telling LLVM so lets it drop the
            // closure's test of the `Option`; with it, the split loops look
            // alike and LLVM merges them back into one that tests every row.
            Some(unsafe {
                let base = state.unwrap_unchecked();
                std::hint::assert_unchecked(!base.is_null());
                &*base.add(row)
            })
        } else {
            None
        }
    }
}

unsafe impl<T: Component> QueryData for Option<&mut T> {
    const SEAL: Seal = Seal;
    const DISABLED: bool = T::__DISABLES;
    type Item<'a> = Option<&'a mut T>;
    type Ids = ComponentId;
    type State = Option<*mut T>;
    fn ids(world: &mut World) -> ComponentId {
        world.register::<T>()
    }
    fn ids_in(world: &World) -> Option<ComponentId> {
        world.component_id::<T>()
    }
    fn access(id: &ComponentId, f: &mut impl FnMut(ComponentId, bool, bool)) {
        f(*id, true, false)
    }
    #[inline]
    fn state(arch: &Archetype, id: &ComponentId) -> Option<Option<*mut T>> {
        Some(arch.column_base(*id).map(|p| p as *mut T))
    }
    #[inline]
    fn state_with_columns(
        arch: &Archetype,
        id: &ComponentId,
        column: &mut impl FnMut(ComponentId) -> Option<usize>,
    ) -> Option<Option<*mut T>> {
        Some(
            column(*id)
                .and_then(|index| arch.column_base_at(index))
                .map(<*mut u8>::cast::<T>),
        )
    }
    #[inline(always)]
    unsafe fn fetch<'a>(state: Option<*mut T>, row: usize) -> Option<&'a mut T> {
        state.map(|p| unsafe { &mut *p.add(row) })
    }
    const OPTIONS: u32 = 1;
    #[inline(always)]
    fn present(state: &Option<*mut T>) -> u32 {
        state.is_some() as u32
    }
    #[inline(always)]
    unsafe fn fetch_split<'a, const PRESENT: u32>(state: Option<*mut T>, row: usize, bit: u32) -> Option<&'a mut T> {
        if PRESENT.checked_shr(bit).unwrap_or(0) & 1 != 0 {
            // SAFETY: the caller's contract: the bit is set, so the
            // archetype has the column and `state` is `Some`, a column's
            // base, which is never null. Telling LLVM so lets it drop the
            // closure's test of the `Option`; with it, the split loops look
            // alike and LLVM merges them back into one that tests every row.
            Some(unsafe {
                let base = state.unwrap_unchecked();
                std::hint::assert_unchecked(!base.is_null());
                &mut *base.add(row)
            })
        } else {
            None
        }
    }
}

unsafe impl QueryData for Entity {
    const SEAL: Seal = Seal;
    type Item<'a> = Entity;
    type Ids = ();
    type State = *const Entity;
    fn ids(_: &mut World) {}
    fn ids_in(_: &World) -> Option<()> {
        Some(())
    }
    fn access(_: &(), _: &mut impl FnMut(ComponentId, bool, bool)) {}
    #[inline]
    fn state(arch: &Archetype, _: &()) -> Option<*const Entity> {
        Some(arch.entities.as_ptr())
    }
    #[inline(always)]
    unsafe fn fetch<'a>(state: *const Entity, row: usize) -> Self::Item<'a> {
        unsafe { *state.add(row) }
    }
}

macro_rules! query_tuple {
    ($($t:ident $i:tt),*) => {
        unsafe impl<$($t: QueryData),*> QueryData for ($($t,)*) {
            const SEAL: Seal = Seal;
            type Item<'a> = ($($t::Item<'a>,)*);
            type Ids = ($($t::Ids,)*);
            type State = ($($t::State,)*);
            fn ids(world: &mut World) -> Self::Ids {
                ($($t::ids(world),)*)
            }
            fn ids_in(world: &World) -> Option<Self::Ids> {
                Some(($($t::ids_in(world)?,)*))
            }
            fn access(ids: &Self::Ids, f: &mut impl FnMut(ComponentId, bool, bool)) {
                $($t::access(&ids.$i, f);)*
            }
            #[inline]
            fn state(arch: &Archetype, ids: &Self::Ids) -> Option<Self::State> {
                Some(($($t::state(arch, &ids.$i)?,)*))
            }
            #[inline]
            fn state_with_columns(
                arch: &Archetype,
                ids: &Self::Ids,
                column: &mut impl FnMut(ComponentId) -> Option<usize>,
            ) -> Option<Self::State> {
                Some(($($t::state_with_columns(arch, &ids.$i, column)?,)*))
            }
            #[inline(always)]
            unsafe fn fetch<'a>(state: Self::State, row: usize) -> Self::Item<'a> {
                unsafe { ($($t::fetch(state.$i, row),)*) }
            }
            const DISABLED: bool = false $(|| $t::DISABLED)*;
            const OPTIONS: u32 = 0 $(+ $t::OPTIONS)*;
            #[inline(always)]
            #[allow(unused_assignments)]
            fn present(state: &Self::State) -> u32 {
                let (mut bits, mut at) = (0u32, 0u32);
                $(
                    bits |= $t::present(&state.$i).checked_shl(at).unwrap_or(0);
                    at += $t::OPTIONS;
                )*
                bits
            }
            #[inline(always)]
            #[allow(unused_assignments)]
            unsafe fn fetch_split<'a, const PRESENT: u32>(state: Self::State, row: usize, bit: u32) -> Self::Item<'a> {
                let mut at = bit;
                // SAFETY: the caller's contract, element by element: each
                // gets the bits from its own first `Option` on.
                unsafe {
                    ($({
                        let item = $t::fetch_split::<PRESENT>(state.$i, row, at);
                        at += $t::OPTIONS;
                        item
                    },)*)
                }
            }
        }
    };
}
query_tuple!(A 0);
query_tuple!(A 0, B 1);
query_tuple!(A 0, B 1, C 2);
query_tuple!(A 0, B 1, C 2, D 3);
query_tuple!(A 0, B 1, C 2, D 3, E 4);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
query_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);

/// Panics if a query asks for the same component twice with at least one `&mut`.
pub(crate) fn check_aliasing<Q: QueryData>(world: &World, ids: &Q::Ids) {
    const MAX: usize = 32;
    let mut seen = [(ComponentId(0), false); MAX];
    let mut n = 0;
    Q::access(ids, &mut |id, mutable, _| {
        for &(other, other_mut) in &seen[..n] {
            if other == id && (mutable || other_mut) {
                panic!(
                    "query `{}` accesses `{}` twice, once mutably; remove the duplicate access or split it into sequential queries",
                    std::any::type_name::<Q>(),
                    world.component_info(id).name()
                );
            }
        }
        assert!(
            n < MAX,
            "query `{}` touches more than {MAX} components",
            std::any::type_name::<Q>()
        );
        seen[n] = (id, mutable);
        n += 1;
    });
}

/// Filters added with [`Query::filter`]. Inline storage, so running a
/// filtered query doesn't allocate.
///
/// An archetype matches when it has every `with` component, none of the
/// `without` components, and satisfies each `Or` clause: clause `c` holds
/// the terms `any[start..any_end[c]]`, and term `i` asks for presence when
/// bit `i` of `any_has` is set, absence otherwise.
///
/// `Added` and `Changed` filters also pick rows inside a matching archetype
/// (see [`Filters::row_filter`]). One that must hold is a `with` whose bit
/// is set in `with_added` or `with_changed`; inside an `Or`, bit `i` of
/// `any_added` or `any_changed` marks term `i` (which then asks for presence
/// too).
///
/// Public but not exported: it can't be named outside this crate, which
/// seals [`QueryFilter`], [`OrTerm`] and [`OrTerms`].
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub struct Filters {
    with: [ComponentId; MAX_WITH],
    without: [ComponentId; MAX_WITHOUT],
    n_with: u8,
    n_without: u8,
    any: [ComponentId; MAX_OR_TERMS],
    any_has: u16,
    any_end: [u8; MAX_OR],
    n_any: u8,
    n_terms: u8,
    with_added: u8,
    with_changed: u8,
    any_added: u16,
    any_changed: u16,
    /// Match disabled entities too: the query asked for them, or names the
    /// component that disables.
    pub(crate) all: bool,
}

const MAX_WITH: usize = 8;
/// More than `with`: "the plain ones" leaves out every special kind by name.
const MAX_WITHOUT: usize = 12;
const MAX_TICKS: usize = 4;
const MAX_OR: usize = 4;
const MAX_OR_TERMS: usize = 16;

impl Filters {
    /// The filters a query of `Q` starts with.
    pub(crate) fn of<Q: QueryData>() -> Self {
        Self {
            all: Q::DISABLED,
            ..Self::default()
        }
    }

    /// Whether an `Added` or `Changed` filter here reads the stamps of
    /// component `id`.
    pub(crate) fn reads_stamps_of(&self, id: ComponentId) -> bool {
        let ticks = self.with_added | self.with_changed;
        let any_ticks = self.any_added | self.any_changed;
        (0..self.n_with as usize).any(|i| ticks >> i & 1 != 0 && self.with[i] == id)
            || (0..self.n_terms as usize).any(|i| any_ticks >> i & 1 != 0 && self.any[i] == id)
    }

    /// Always inlined: the query loops rely on it to specialize their
    /// archetype loop for the filters in use.
    #[inline(always)]
    pub(crate) fn matches(&self, arch: &Archetype) -> bool {
        if (arch.disabled() && !self.all)
            || !self.with[..self.n_with as usize].iter().all(|&id| arch.has(id))
            || self.without[..self.n_without as usize].iter().any(|&id| arch.has(id))
        {
            return false;
        }
        let mut start = 0;
        for &end in &self.any_end[..self.n_any as usize] {
            let end = end as usize;
            let any = (start..end).any(|i| arch.has(self.any[i]) == (self.any_has >> i & 1 != 0));
            if !any {
                return false;
            }
            start = end;
        }
        true
    }

    /// [`matches`](Self::matches) as a call, for the loops of worlds that
    /// track changes: they exist next to the plain ones at every call site,
    /// so they stay small.
    #[inline(never)]
    fn matches_tracked(&self, arch: &Archetype) -> bool {
        self.matches(arch)
    }

    pub(crate) fn add_with(&mut self, id: ComponentId) {
        if self.with[..self.n_with as usize].contains(&id) {
            return;
        }
        assert!(
            (self.n_with as usize) < MAX_WITH,
            "at most {MAX_WITH} `with` filters per query"
        );
        self.with[self.n_with as usize] = id;
        self.n_with += 1;
    }

    pub(crate) fn add_without(&mut self, id: ComponentId) {
        if self.without[..self.n_without as usize].contains(&id) {
            return;
        }
        assert!(
            (self.n_without as usize) < MAX_WITHOUT,
            "at most {MAX_WITHOUT} `without` filters per query"
        );
        self.without[self.n_without as usize] = id;
        self.n_without += 1;
    }

    /// Adds a term to the `Or` clause being built: the terms after the last
    /// closed clause.
    pub(crate) fn add_or_term(&mut self, id: ComponentId, has: bool) {
        let n = self.n_terms as usize;
        assert!(
            n < MAX_OR_TERMS,
            "at most {MAX_OR_TERMS} components across a query's `Or` filters"
        );
        self.any[n] = id;
        if has {
            self.any_has |= 1 << n;
        }
        self.n_terms += 1;
    }

    /// Adds an `Added` (`added`) or `Changed` filter on component `id` that
    /// must hold; the component must be tracked.
    pub(crate) fn add_tick(&mut self, id: ComponentId, added: bool) {
        self.add_with(id);
        let n = self.n_with as usize;
        let i = self.with[..n].iter().position(|&with| with == id).expect("just added");
        let filters = self.with_added.count_ones() + self.with_changed.count_ones();
        let mask = if added {
            &mut self.with_added
        } else {
            &mut self.with_changed
        };
        if *mask >> i & 1 != 0 {
            return;
        }
        assert!(
            filters < MAX_TICKS as u32,
            "at most {MAX_TICKS} `Added`/`Changed` filters per query outside `Or`"
        );
        *mask |= 1 << i;
    }

    /// Adds an `Added` (`added`) or `Changed` term on component `id` to the
    /// `Or` clause being built; the component must be tracked.
    pub(crate) fn add_or_tick(&mut self, id: ComponentId, added: bool) {
        let n = self.n_terms as usize;
        self.add_or_term(id, true);
        if added {
            self.any_added |= 1 << n;
        } else {
            self.any_changed |= 1 << n;
        }
    }

    /// Fills `rows` with the row test `Added`/`Changed` filters apply inside
    /// matching archetype `arch`, keeping its clock; `false` (and `rows`
    /// left unspecified) if every row passes: no such filters, or each one
    /// sits in an `Or` that another term already satisfies for all of `arch`.
    #[inline]
    pub(crate) fn fill_row_filter(&self, arch: &Archetype, rows: &mut RowFilter) -> bool {
        let in_or = self.any_added | self.any_changed;
        if self.with_added | self.with_changed == 0 && in_or == 0 {
            return false;
        }
        rows.clear();
        let asks = rows.asks_changed();
        let with_changed = if asks { self.with_changed } else { 0 };
        for i in 0..self.n_with as usize {
            for (mask, added) in [(self.with_added, true), (with_changed, false)] {
                if mask >> i & 1 != 0 {
                    let stamps = arch.read_stamps(self.with[i], added);
                    rows.term(stamps.expect("an `Added`/`Changed` filter's component is present and tracked"));
                    rows.close();
                }
            }
        }
        let mut start = 0;
        for &end in &self.any_end[..self.n_any as usize] {
            let end = end as usize;
            let whole = (start..end).any(|i| {
                if in_or >> i & 1 == 0 {
                    return arch.has(self.any[i]) == (self.any_has >> i & 1 != 0);
                }
                !asks && self.any_changed >> i & 1 != 0 && arch.has(self.any[i])
            });
            if !whole {
                for i in (start..end).filter(|i| in_or >> i & 1 != 0) {
                    if let Some(stamps) = arch.read_stamps(self.any[i], self.any_added >> i & 1 != 0) {
                        rows.term(stamps);
                    }
                }
                rows.close();
            }
            start = end;
        }
        !rows.is_empty()
    }

    /// These filters, matching disabled entities too if `all`.
    pub(crate) fn with_disabled(mut self, all: bool) -> Self {
        self.all = all;
        self
    }

    /// Whether a filter asks for a component `f` picks.
    pub(crate) fn asks_for(&self, f: impl Fn(ComponentId) -> bool) -> bool {
        self.with[..self.n_with as usize].iter().any(|&id| f(id))
            || (0..self.n_terms as usize).any(|i| self.any_has >> i & 1 != 0 && f(self.any[i]))
    }

    /// Converts required predicates into singleton clauses. Only construction
    /// uses this representation; the matching loops and cache key stay unchanged.
    pub(crate) fn into_clauses(self) -> Self {
        let mut out = Self::default();
        for i in 0..self.n_with as usize {
            let added = self.with_added >> i & 1 != 0;
            let changed = self.with_changed >> i & 1 != 0;
            if !added && !changed {
                out.add_or_term(self.with[i], true);
                out.close_or();
            }
            for (enabled, added) in [(added, true), (changed, false)] {
                if enabled {
                    out.add_or_tick(self.with[i], added);
                    out.close_or();
                }
            }
        }
        for &id in &self.without[..self.n_without as usize] {
            out.add_or_term(id, false);
            out.close_or();
        }
        out.append_clauses(&self);
        out
    }

    /// An empty disjunction is false; an empty conjunction (Default) is true.
    pub(crate) fn never() -> Self {
        let mut out = Self::default();
        out.close_or();
        out
    }

    fn copy_terms(&mut self, from: &Self, start: usize, end: usize) {
        for i in start..end {
            let n = self.n_terms;
            self.add_or_term(from.any[i], from.any_has >> i & 1 != 0);
            self.any_added |= ((from.any_added >> i) & 1) << n;
            self.any_changed |= ((from.any_changed >> i) & 1) << n;
        }
    }

    pub(crate) fn append_clauses(&mut self, other: &Self) {
        self.all |= other.all;
        let mut start = 0;
        for &end in &other.any_end[..other.n_any as usize] {
            self.copy_terms(other, start, end as usize);
            self.close_or();
            start = end as usize;
        }
    }

    /// Distribute OR over AND: (a AND b) OR c = (a OR c) AND (b OR c).
    /// Both operands contain only clauses. Bounds are checked before each
    /// write, so expansion stays inline and fails with the usual limit errors.
    pub(crate) fn disjoin(&self, other: &Self) -> Self {
        let mut out = Self {
            all: self.all || other.all,
            ..Self::default()
        };
        let mut left = 0;
        for &left_end in &self.any_end[..self.n_any as usize] {
            let mut right = 0;
            for &right_end in &other.any_end[..other.n_any as usize] {
                out.copy_terms(self, left, left_end as usize);
                out.copy_terms(other, right, right_end as usize);
                out.close_or();
                right = right_end as usize;
            }
            left = left_end as usize;
        }
        out
    }

    /// Closes the `Or` clause being built.
    pub(crate) fn close_or(&mut self) {
        assert!(
            (self.n_any as usize) < MAX_OR,
            "at most {MAX_OR} `Or` filters per query"
        );
        self.any_end[self.n_any as usize] = self.n_terms;
        self.n_any += 1;
    }
}

/// Resolve a hinted column under the live archetype borrow. A component
/// outside the signature (for example an optional fetch) uses the scan.
#[inline]
pub(crate) fn column_with_hint(
    arch: &Archetype,
    hints: Option<cache::ColumnHints<'_>>,
    id: ComponentId,
) -> Option<usize> {
    if let Some(index) = hints.and_then(|hints| hints.get(id)) {
        debug_assert_eq!(arch.component_ids()[index], id);
        Some(index)
    } else {
        arch.column_index(id)
    }
}

#[inline]
pub(crate) fn state_with_hints<Q: QueryData>(
    arch: &Archetype,
    ids: &Q::Ids,
    hints: Option<cache::ColumnHints<'_>>,
) -> Option<Q::State> {
    match hints {
        Some(hints) => Q::state_with_columns(arch, ids, &mut |id| column_with_hint(arch, Some(hints), id)),
        None => Q::state(arch, ids),
    }
}

struct ArchetypeScan<'a> {
    all: &'a [Archetype],
    indices: Option<std::slice::Iter<'a, u32>>,
    next: usize,
}

impl<'a> ArchetypeScan<'a> {
    #[inline]
    fn next_indexed(&mut self) -> Option<(usize, &'a Archetype)> {
        let index = if let Some(indices) = &mut self.indices {
            *indices.next()? as usize
        } else {
            let index = self.next;
            self.next += 1;
            index
        };
        Some((index, self.all.get(index)?))
    }
}

impl<'a> Iterator for ArchetypeScan<'a> {
    type Item = &'a Archetype;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.next_indexed().map(|(_, arch)| arch)
    }
}

pub(crate) struct Archetypes<'a> {
    scan: ArchetypeScan<'a>,
    pub(crate) columns: Option<&'a cache::ColumnRows>,
    next_column: usize,
}

impl<'a> Archetypes<'a> {
    #[inline]
    pub(crate) fn new(
        all: &'a [Archetype],
        indices: Option<&'a [u32]>,
        next: usize,
        columns: Option<&'a cache::ColumnRows>,
    ) -> Self {
        Self {
            scan: ArchetypeScan {
                all,
                indices: indices.map(<[u32]>::iter),
                next,
            },
            columns,
            next_column: 0,
        }
    }

    /// The next archetype and its index in the world's archetype list.
    #[inline]
    pub(crate) fn next_indexed(&mut self) -> Option<(usize, &'a Archetype)> {
        let matched = self.scan.next_indexed()?;
        self.next_column += 1;
        Some(matched)
    }

    #[inline]
    pub(crate) fn next_with_columns(&mut self) -> Option<(&'a Archetype, Option<cache::ColumnHints<'a>>)> {
        let row = self.next_column;
        let (_, arch) = self.next_indexed()?;
        Some((arch, self.columns.map(|columns| columns.row(row))))
    }
}

impl<'a> Iterator for Archetypes<'a> {
    type Item = &'a Archetype;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.next_indexed().map(|(_, arch)| arch)
    }
}

/// One entry of a parallel query's work plan: rows `start..end` of archetype
/// `arch`, which are the query's positions `base..base + (end - start)`.
#[cfg(feature = "parallel")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParTask {
    arch: usize,
    match_ordinal: usize,
    start: usize,
    end: usize,
    base: usize,
}

/// The storage of the parallel work plan, owned by the world and reused by
/// every parallel query, so a steady-state parallel query doesn't allocate.
/// Holds only archetype indices and row ranges between queries, never
/// component pointers.
///
/// It shrinks after a burst (a `Changed` query with many short runs, say):
/// every `PAR_PLAN_SHRINK_WINDOW` plans, storage over `PAR_PLAN_RETAIN`
/// entries that is more than four times the largest plan of that window is
/// cut to twice that plan (at least `PAR_PLAN_RETAIN`). Plans of a steady
/// size never reallocate.
#[cfg(feature = "parallel")]
#[derive(Default)]
pub(crate) struct ParPlan {
    tasks: Vec<ParTask>,
    /// The largest plan, and the number of plans, since the last check.
    peak: usize,
    plans: usize,
}

/// Plans between checks whether the plan storage can shrink. Smaller under
/// Miri, where the tests that fill a whole window would run for hours.
#[cfg(feature = "parallel")]
const PAR_PLAN_SHRINK_WINDOW: usize = if cfg!(miri) { 8 } else { 64 };
/// Plan entries kept whatever the recent plans used (32 bytes each). Smaller
/// under Miri for the same reason.
#[cfg(feature = "parallel")]
const PAR_PLAN_RETAIN: usize = if cfg!(miri) { 64 } else { 4096 };

#[cfg(feature = "parallel")]
impl ParPlan {
    /// The storage for a new plan, empty.
    fn take(&mut self) -> Vec<ParTask> {
        let mut tasks = std::mem::take(&mut self.tasks);
        tasks.clear();
        tasks
    }

    /// Takes the storage back after a plan ran.
    fn give_back(&mut self, mut tasks: Vec<ParTask>) {
        self.peak = self.peak.max(tasks.len());
        self.plans += 1;
        if self.plans >= PAR_PLAN_SHRINK_WINDOW {
            if tasks.capacity() > PAR_PLAN_RETAIN && tasks.capacity() / 4 > self.peak {
                tasks.clear();
                tasks.shrink_to((2 * self.peak).max(PAR_PLAN_RETAIN));
            }
            self.peak = 0;
            self.plans = 0;
        }
        self.tasks = tasks;
    }

    /// Entries the storage holds room for.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.tasks.capacity()
    }
}

/// Fewest rows per parallel chunk: cheap loops stay vectorized and
/// scheduling stays negligible. Tiny under Miri, so tests reach the
/// multi-chunk path with few rows.
#[cfg(feature = "parallel")]
const PAR_MIN_CHUNK: usize = if cfg!(miri) { 64 } else { 512 };
/// Most rows per parallel chunk, so big queries split into enough chunks to
/// balance uneven per-entity work.
#[cfg(feature = "parallel")]
const PAR_MAX_CHUNK: usize = if cfg!(miri) { 64 } else { 8192 };
/// A loop runs its first rows on the calling thread, timed, and stays there
/// when what is left would take less than this many nanoseconds: below that,
/// waking other threads costs more than it saves. The measured crossover is
/// in `crates/ponko_bench/PAR_ARCHETYPES.md`. Zero under Miri, so tests always
/// reach the parallel path.
#[cfg(feature = "parallel")]
const PAR_SERIAL_BUDGET_NS: u128 = if cfg!(miri) { 0 } else { 50_000 };
/// The same for a loop of up to `PAR_MIN_CHUNK` rows, which wins less: some
/// of it is over when the others have woken up.
#[cfg(feature = "parallel")]
const PAR_SHORT_BUDGET_NS: u128 = if cfg!(miri) { u128::MAX } else { 150_000 };
/// The same while other programs keep the cores busy: about as long as a loop
/// waits when one of its threads loses its core.
#[cfg(feature = "parallel")]
const PAR_STRAINED_BUDGET_NS: u128 = if cfg!(miri) { 0 } else { 8_000_000 };
/// After how many rows the clock is read, and the shortest time that counts
/// there. A loop that is clearly over the budget after the first few goes
/// parallel at once, so heavy work runs little on one thread before the
/// others start. A tick of the clock is about 42 ns on Apple silicon: shorter
/// times can't tell cheap rows from heavy ones, so the next step decides.
#[cfg(feature = "parallel")]
const PAR_PROBES: [(usize, u128); 3] = [(8, 1_000), (64, 250), (PAR_MIN_CHUNK, 0)];
/// How long a chunk of heavy rows takes: the last ones are done at about the
/// same time, and handing one out costs nothing against it.
#[cfg(feature = "parallel")]
const PAR_CHUNK_NS: u128 = 25_000;

/// A parallel query's work plan: its rows in query order, how many there
/// are, the chunk size to split them into (`None`: run on this thread), and
/// whether to time its first rows on this thread before deciding (not on
/// the web, which has no clock to time them with).
#[cfg(feature = "parallel")]
struct Plan {
    tasks: Vec<ParTask>,
    cached_columns: bool,
    total: usize,
    chunk: Option<usize>,
    probe: bool,
}

#[cfg(feature = "parallel")]
impl Plan {
    /// Runs the positions that stay on this thread, by calling
    /// `serial(lo, hi)`, and returns where the parallel part starts and its
    /// chunk size, if there is one.
    fn run_serial_part(&self, serial: impl FnMut(usize, usize)) -> Option<(usize, usize)> {
        // The clock starts at its first reading, when the probe starts.
        let mut start = None;
        let clock = move || start.get_or_insert_with(std::time::Instant::now).elapsed().as_nanos();
        self.run_serial_part_timed(serial, clock, crate::par::strained)
    }

    /// [`run_serial_part`](Self::run_serial_part) with the clock given:
    /// `elapsed()` is the time in nanoseconds since its first call.
    ///
    /// Reads the clock at `PAR_PROBES`. If the rows so far project what is
    /// left to over the budget, that goes parallel, in chunks of the plan's
    /// size or, if the rows are heavy, of about `PAR_CHUNK_NS`. Otherwise the
    /// whole loop runs here, and so does one of a few milliseconds while
    /// other programs keep the cores busy (`strained`).
    fn run_serial_part_timed(
        &self,
        mut serial: impl FnMut(usize, usize),
        mut elapsed: impl FnMut() -> u128,
        strained: impl Fn() -> bool,
    ) -> Option<(usize, usize)> {
        let Some(chunk) = self.chunk else {
            serial(0, self.total);
            return None;
        };
        if !self.probe {
            return Some((0, chunk));
        }
        let budget = if self.total <= PAR_MIN_CHUNK {
            PAR_SHORT_BUDGET_NS
        } else {
            PAR_SERIAL_BUDGET_NS
        };
        let mut done = 0;
        elapsed();
        for (rows, least) in PAR_PROBES {
            let upto = rows.min(self.total);
            serial(done, upto);
            done = upto;
            if done == self.total {
                return None;
            }
            let spent = elapsed();
            let left = (self.total - done) as u128;
            let left = spent * left / done as u128;
            if spent >= least && left >= budget {
                if left < PAR_STRAINED_BUDGET_NS && strained() {
                    break;
                }
                let heavy = PAR_CHUNK_NS * done as u128 / spent.max(1);
                return Some((done, chunk.min(heavy.max(1) as usize)));
            }
        }
        serial(done, self.total);
        None
    }
}

/// What every thread of a parallel query reads: the archetypes, the plan
/// and the query's component ids.
#[cfg(feature = "parallel")]
struct ParWork<'a, Q: QueryData> {
    archetypes: &'a [Archetype],
    tasks: &'a [ParTask],
    columns: Option<&'a cache::ColumnRows>,
    ids: Q::Ids,
}

// SAFETY: every field is `Sync`: archetypes (whose components are
// `Send + Sync`), tasks, and `Q::Ids` (bounded `Send + Sync` by
// `QueryData`). Only the `Q` parameter keeps this from being automatic, and
// no `Q` value is stored. Fetching rows through the shared archetypes is what
// `ParWork::visit`'s contract covers; that `Q::fetch` may run on any thread
// is part of `QueryData`'s contract, which only this crate implements (the
// trait is sealed).
#[cfg(feature = "parallel")]
unsafe impl<Q: QueryData> Sync for ParWork<'_, Q> {}

#[cfg(feature = "parallel")]
impl<Q: QueryData> ParWork<'_, Q> {
    /// [`visit`](Self::visit) with a shared `f`, in a function of its own.
    ///
    /// Taking `f` by reference as an argument tells the compiler that what
    /// the closure captured doesn't change during the loop (it is borrowed
    /// shared), so a value it captured is loaded once, not at every row.
    /// Without that, a write through the query's `&mut` items might have
    /// changed it, and the loop stays scalar.
    ///
    /// # Safety
    /// As for [`visit`](Self::visit).
    #[inline(never)]
    unsafe fn visit_shared<F: Fn(usize, Q::Item<'_>)>(&self, lo: usize, hi: usize, f: &F) {
        // SAFETY: the caller's contract.
        unsafe { self.visit(lo, hi, f) }
    }

    /// Writes `f(item)` for the query positions `lo..hi`, in order, to
    /// `out[*len..]`, counting each write in `*len` before calling `f` again
    /// (so a panic in `f` leaves `*len` naming exactly the values written).
    /// For [`Query::par_collect_into`] of results that need `Drop`, in a
    /// function of its own like [`visit_shared`](Self::visit_shared): `f` is
    /// borrowed shared, so a value it captured is loaded once.
    ///
    /// # Safety
    /// As for [`visit`](Self::visit), and `out` has room for `hi - lo` more
    /// values after the first `*len`, which no one else writes or reads
    /// meanwhile.
    #[inline(never)]
    unsafe fn visit_collect<R, F: Fn(Q::Item<'_>) -> R>(
        &self,
        lo: usize,
        hi: usize,
        f: &F,
        out: *mut R,
        len: &mut usize,
    ) {
        // SAFETY: the caller's contract; each write goes to a slot past the
        // ones counted, which the caller reserved for this range.
        unsafe {
            self.visit(lo, hi, |_, item| {
                let value = f(item);
                out.add(*len).write(value);
                *len += 1;
            })
        }
    }

    /// Calls `f(i, item)` for the query positions `lo..hi`, in order.
    ///
    /// # Safety
    /// The plan was built under the query's (still held) world borrow, whose
    /// access was validated, and no other thread visits any of these
    /// positions at the same time.
    #[inline(always)]
    unsafe fn visit(&self, lo: usize, hi: usize, mut f: impl FnMut(usize, Q::Item<'_>)) {
        // The task holding position `lo`: tasks are in position order.
        let mut t = self.tasks.partition_point(|t| t.base + (t.end - t.start) <= lo);
        let mut pos = lo;
        while pos < hi {
            let task = self.tasks[t];
            let columns = self.columns.map(|rows| rows.row(task.match_ordinal));
            let state = state_with_hints::<Q>(&self.archetypes[task.arch], &self.ids, columns)
                .expect("a planned archetype matches the query while it runs");
            let first = task.start + (pos - task.base);
            let last = task.end.min(task.start + (hi - task.base));
            // Rows `first..last`, looped as `for_each` loops them: split on
            // which `Option` components the archetype has, so no row tests it.
            // SAFETY: the rows are below the archetype's length (planned under
            // the same borrow) and only this thread visits them now.
            unsafe {
                for_rows_at::<Q>(state, first..last, &mut |row, item| {
                    f(task.base + row - task.start, item)
                })
            };
            pos = task.base + (last - task.start);
            t += 1;
        }
    }
}

/// A typed query filter for [`Query::filter`]: [`With<T>`], [`Without<T>`],
/// [`Added<T>`](crate::Added), [`Changed<T>`](crate::Changed), [`Or`], or a
/// tuple of filters that must all hold (up to 8).
///
/// Name a filter you reuse across systems:
///
/// ```
/// # use ponko_ecs::*;
/// #[derive(Component)]
/// struct Health(i32);
/// #[derive(Component)]
/// struct Player;
/// #[derive(Component)]
/// struct Enemy;
/// #[derive(Component)]
/// struct Dead;
///
/// /// Living characters: players or enemies, not dead.
/// type Living = (Or<(With<Player>, With<Enemy>)>, Without<Dead>);
///
/// let mut world = World::new();
/// world.spawn((Health(10), Player));
/// world.spawn((Health(5), Enemy, Dead));
/// world.spawn((Health(1),));
///
/// assert_eq!(world.query::<&Health>().filter::<Living>().count(), 1);
/// ```
///
/// Implemented by this crate only: combine the provided filters.
pub trait QueryFilter {
    #[doc(hidden)]
    #[track_caller]
    fn add(world: &mut World, filters: &mut Filters);

    /// Adds the filter for a [`ViewQuery`](crate::ViewQuery): from a
    /// shared world, checked against the view's declaration.
    #[doc(hidden)]
    #[track_caller]
    fn add_shared(cx: &mut SharedFilters<'_>);
}

/// An arm of an [`Or`] filter: a provided filter or a tuple whose filters
/// must all hold. Tuples and `Or`s can nest within one another.
///
/// Implemented by this crate only: combine the provided filters.
pub trait OrTerm: QueryFilter {}

/// The terms of an [`Or`] filter: a tuple of 0 to 8 [`OrTerm`]s.
pub trait OrTerms {
    #[doc(hidden)]
    #[track_caller]
    fn add_terms(world: &mut World, filters: &mut Filters);

    #[doc(hidden)]
    #[track_caller]
    fn add_shared_terms(cx: &mut SharedFilters<'_>);
}

/// Filter: the entity has component `T` (it isn't fetched).
pub struct With<T>(PhantomData<fn() -> T>);

/// Filter: the entity doesn't have component `T`.
pub struct Without<T>(PhantomData<fn() -> T>);

/// Filter: at least one arm holds. A tuple arm requires all its filters:
/// `Or<((With<A>, With<B>), Without<C>)>` means "A and B, or no C".
/// Tuples (up to 8 filters) and `Or`s can nest.
///
/// Filters use inline storage. An `Or` is expanded into ANDed clauses:
/// `(A AND B) OR C` becomes `(A OR C) AND (B OR C)`. A query takes at
/// most 4 such clauses with 16 component predicates between them, including
/// repeated predicates introduced by expansion. Exceeding either limit panics.
/// `Or<()>` matches nothing; an empty tuple arm `Or<((), With<A>)>`
/// matches everything.
///
/// ```
/// # use ponko_ecs::*;
/// #[derive(Component)]
/// struct A;
/// #[derive(Component)]
/// struct B;
/// #[derive(Component)]
/// struct C;
/// let mut world = World::new();
/// world.spawn((A, B, C));
/// world.spawn((C,));
/// assert_eq!(world.query::<Entity>().filter::<Or<((With<A>, With<B>), Without<C>)>>().count(), 1);
/// ```
pub struct Or<T>(PhantomData<fn() -> T>);

impl<T: Component> QueryFilter for With<T> {
    fn add(world: &mut World, filters: &mut Filters) {
        filters.all |= T::__DISABLES;
        filters.add_with(world.register::<T>());
    }
    fn add_shared(cx: &mut SharedFilters<'_>) {
        cx.include_disabled(T::__DISABLES);
        cx.with(cx.world.component_id::<T>());
    }
}

impl<T: Component> QueryFilter for Without<T> {
    fn add(world: &mut World, filters: &mut Filters) {
        filters.add_without(world.register::<T>());
    }
    fn add_shared(cx: &mut SharedFilters<'_>) {
        cx.without(cx.world.component_id::<T>());
    }
}

impl<T: OrTerms> QueryFilter for Or<T> {
    fn add(world: &mut World, filters: &mut Filters) {
        T::add_terms(world, filters);
    }
    fn add_shared(cx: &mut SharedFilters<'_>) {
        T::add_shared_terms(cx);
    }
}

impl<T: Component> OrTerm for With<T> {}
impl<T: Component> OrTerm for Without<T> {}
impl<T: OrTerms> OrTerm for Or<T> {}

impl QueryFilter for () {
    fn add(_: &mut World, _: &mut Filters) {}
    fn add_shared(_: &mut SharedFilters<'_>) {}
}
impl OrTerm for () {}
impl OrTerms for () {
    fn add_terms(_: &mut World, filters: &mut Filters) {
        filters.append_clauses(&Filters::never());
    }
    fn add_shared_terms(cx: &mut SharedFilters<'_>) {
        cx.append_clauses(&Filters::never());
    }
}

macro_rules! filter_tuple {
    ($($t:ident),*) => {
        impl<$($t: QueryFilter),*> QueryFilter for ($($t,)*) {
            fn add(world: &mut World, filters: &mut Filters) {
                $($t::add(world, filters);)*
            }
            fn add_shared(cx: &mut SharedFilters<'_>) {
                $($t::add_shared(cx);)*
            }
        }
        impl<$($t: OrTerm),*> OrTerm for ($($t,)*) {}
        impl<$($t: OrTerm),*> OrTerms for ($($t,)*) {
            fn add_terms(world: &mut World, filters: &mut Filters) {
                let mut union = Filters::never();
                $(
                    let mut arm = Filters::default();
                    $t::add(world, &mut arm);
                    union = union.disjoin(&arm.into_clauses());
                )*
                filters.append_clauses(&union);
            }
            fn add_shared_terms(cx: &mut SharedFilters<'_>) {
                let mut union = Filters::never();
                $(union = union.disjoin(&cx.or_arm::<$t>());)*
                cx.append_clauses(&union);
            }
        }
    };
}
filter_tuple!(A);
filter_tuple!(A, B);
filter_tuple!(A, B, C);
filter_tuple!(A, B, C, D);
filter_tuple!(A, B, C, D, E);
filter_tuple!(A, B, C, D, E, F);
filter_tuple!(A, B, C, D, E, F, G);
filter_tuple!(A, B, C, D, E, F, G, H);

/// A query over a [`World`], created by [`World::query`].
///
/// ```
/// # use ponko_ecs::*;
/// #[derive(Component)]
/// struct Pos(f32);
/// #[derive(Component)]
/// struct Vel(f32);
/// #[derive(Component)]
/// struct Frozen;
///
/// let mut world = World::new();
/// world.spawn((Pos(0.0), Vel(1.0)));
/// world.spawn((Pos(0.0), Vel(1.0), Frozen));
///
/// world.query::<(&mut Pos, &Vel)>().filter::<Without<Frozen>>().for_each(|(p, v)| p.0 += v.0);
///
/// let moved = world.query::<&Pos>().iter().filter(|p| p.0 > 0.0).count();
/// assert_eq!(moved, 1);
/// ```
#[must_use = "a query does nothing until iterated"]
pub struct Query<'w, Q: QueryData> {
    pub(crate) world: &'w mut World,
    pub(crate) ids: Q::Ids,
    filters: Filters,
    cache: QueryCache,
    /// What `Added`/`Changed` filters compare against, if not the world's
    /// [`changes_since`](World::changes_since).
    since: Option<Tick>,
}

impl<'w, Q: QueryData> Query<'w, Q> {
    pub(crate) fn new(world: &'w mut World) -> Self {
        let ids = Q::ids(world);
        check_aliasing::<Q>(world, &ids);
        world
            .recorder
            .note(|l| Q::access(&ids, &mut |id, write, _| l.component(id, write)));
        Query {
            world,
            ids,
            filters: Filters::of::<Q>(),
            cache: QueryCache::Auto,
            since: None,
        }
    }

    /// The query's filters.
    pub(crate) fn filters(&self) -> Filters {
        self.filters
    }

    /// The world's current tick and this query's `since`, for change stamps.
    #[inline]
    fn clock(&self) -> Clock {
        let since = self.since.unwrap_or(self.world.changes_since());
        Clock::new(self.world.change_tick(), since)
    }

    /// Whether any component of the world is tracked. The loops test this
    /// before an archetype's own flag, so a world that tracks nothing doesn't
    /// even read that flag.
    #[inline]
    fn tracking(&self) -> bool {
        self.world.tracks_changes()
    }

    /// The archetypes to visit: every one, or the candidates the world's
    /// index holds for this query's signature (see [`QueryCachePolicy`]).
    /// The loops test their filters and resolve their columns either way.
    #[inline]
    fn archetypes(&mut self) -> Archetypes<'_> {
        // Field by field, never the world as a whole: a `Lookup` reads the
        // entity table and the archetypes through raw pointers while this
        // query loops, and a `&mut World` made here would end them.
        // The whole cost of the index for a world it doesn't apply to.
        // In a world with many empty archetypes, a scan visits the list of
        // those with entities (`World::slots`).
        let scan = self.world.slots.scan();
        if self.cache == QueryCache::Never || self.world.archetypes.len() < self.world.query_matches.min_archetypes() {
            return Archetypes::new(&self.world.archetypes, scan, 0, None);
        }
        let key = cache::signature::<Q>(&self.ids, &self.filters);
        self.world
            .query_matches
            .archetypes(&self.world.archetypes, &key, self.cache, scan)
    }

    /// Index this query's signature in the world now, instead of leaving it
    /// to the world's [`QueryCachePolicy`]: on its first use, and however
    /// many archetypes it matches.
    ///
    /// Most queries don't need this: a world with many archetypes (64 by
    /// default) indexes the signatures that repeat and that leave archetypes
    /// out, by itself. The hint is for a query the policy would skip, such
    /// as one that runs rarely but must not scan when it does. It changes
    /// no result: the same entities come back in the same order.
    ///
    /// The hint is ignored where the index isn't used at all: in worlds
    /// with fewer archetypes than
    /// [`min_archetypes`](QueryCachePolicy::min_archetypes), when the index
    /// is [off](QueryCachePolicy::off) or full. Remembering a signature and
    /// listing newly created archetypes may allocate; repeating a query
    /// doesn't.
    ///
    /// Only archetype indices are kept, never component pointers. Archetypes
    /// created later are matched before the next traversal, and an archetype
    /// that empties stays listed for when it is populated again. Optional
    /// components and mutability aren't part of the signature.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Health(i32);
    /// #[derive(Component)]
    /// struct Boss;
    /// let mut world = World::new();
    /// world.spawn((Health(100), Boss));
    /// assert_eq!(world.query::<&Health>().filter::<With<Boss>>().cached().count(), 1);
    /// ```
    pub fn cached(mut self) -> Self {
        self.cache = QueryCache::Always;
        self
    }

    /// Never use the world's archetype index for this query: test every
    /// archetype, as a world with the index
    /// [off](QueryCachePolicy::off) does for all of them. The results are
    /// the same; use it to compare, or for a query that is known to match
    /// nearly every archetype.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Health(i32);
    /// let mut world = World::new();
    /// world.spawn((Health(100),));
    /// assert_eq!(world.query::<&Health>().uncached().count(), 1);
    /// ```
    pub fn uncached(mut self) -> Self {
        self.cache = QueryCache::Never;
        self
    }

    /// Only match entities that pass the typed filter `F`: [`With`],
    /// [`Without`], [`Added`](crate::Added), [`Changed`](crate::Changed),
    /// [`Or`], or a tuple of them that must all hold. Calls combine: every
    /// filter must hold. `Added` and `Changed` pick single entities, and
    /// their component must be tracked (see [`World::track_changes`]); the
    /// others pick whole archetypes.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Player;
    /// #[derive(Component)]
    /// struct Frozen;
    /// let mut world = World::new();
    /// world.spawn((Pos(0.0), Player));
    /// world.spawn((Pos(0.0), Player, Frozen));
    ///
    /// // Has `Player` (not fetched), and no `Frozen`.
    /// let moving = world.query::<&Pos>().filter::<(With<Player>, Without<Frozen>)>().count();
    /// assert_eq!(moving, 1);
    /// ```
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Player;
    /// #[derive(Component)]
    /// struct Enemy;
    /// let mut world = World::new();
    /// world.spawn((Pos(0.0), Player));
    /// world.spawn((Pos(0.0), Enemy));
    /// world.spawn((Pos(0.0),));
    ///
    /// let n = world.query::<&Pos>().filter::<Or<(With<Player>, With<Enemy>)>>().count();
    /// assert_eq!(n, 2);
    /// ```
    ///
    /// # Panics
    ///
    /// With more than 8 different `With` or 12 different `Without` components,
    /// more than 4 expanded `Or` clauses, more than 16 terms across those clauses
    /// (see [`Or`]), or more than 4 `Added`/`Changed` filters outside an `Or`.
    /// With an `Added<T>` or `Changed<T>` whose `T` isn't tracked.
    #[track_caller]
    pub fn filter<F: QueryFilter>(mut self) -> Self {
        F::add(self.world, &mut self.filters);
        self
    }

    /// Also match the entities that are switched off. A query skips those
    /// unless it says this or names the component that disables them (in a
    /// game, `ponko::hierarchy::Disabled`, as in
    /// `.filter::<With<Disabled>>()`).
    pub fn include_disabled(mut self) -> Self {
        self.filters.all = true;
        self
    }

    /// Makes [`Added`](crate::Added) and [`Changed`](crate::Changed) filters
    /// of this query report what happened after `tick`, instead of after the
    /// world's [`changes_since`](World::changes_since). Keep the
    /// [`Tick`] from [`World::advance_change_tick`] to continue where a
    /// reader left off; `Tick::default()` reports everything.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// let mut world = World::new();
    /// world.track_changes::<Pos>();
    /// world.spawn((Pos(0.0),));
    /// let seen = world.advance_change_tick();
    /// let moved = world.spawn((Pos(0.0),));
    /// world.get_mut::<Pos>(moved).unwrap().0 = 1.0;
    ///
    /// let mut changed = world.query::<Entity>().filter::<Changed<Pos>>().since(seen);
    /// assert_eq!(changed.iter().collect::<Vec<_>>(), [moved]);
    /// ```
    pub fn since(mut self, tick: Tick) -> Self {
        self.since = Some(tick);
        self
    }

    /// Runs `f` for every matching entity. The fastest way to loop.
    #[inline]
    pub fn for_each(&mut self, f: impl FnMut(Q::Item<'_>)) {
        if !self.tracking() {
            // The loop of a world that tracks nothing: kept apart from the
            // tracked one, so it is compiled as it would be without change
            // detection.
            let ids = self.ids;
            let filters = self.filters;
            let archetypes = self.archetypes();
            if archetypes.columns.is_some() {
                return Self::for_each_cached_columns(archetypes, ids, filters, f);
            }
            return Self::for_each_scanned_columns(archetypes.scan, ids, filters, f);
        }
        self.for_each_tracked(f);
    }

    /// Give the scan loop its own body so the cached branch does not affect
    /// how LLVM allocates registers in the loop over narrow archetypes.
    #[inline(never)]
    fn for_each_scanned_columns(
        archetypes: ArchetypeScan<'_>,
        ids: Q::Ids,
        filters: Filters,
        mut f: impl FnMut(Q::Item<'_>),
    ) {
        for arch in archetypes {
            let len = arch.len();
            if len == 0 || !filters.matches(arch) {
                continue;
            }
            let Some(state) = Q::state(arch, &ids) else {
                continue;
            };
            // SAFETY: the rows match under the validated query borrow.
            unsafe { for_rows::<Q>(state, 0..len, &mut f) };
        }
    }

    /// Keep the column-cache loop outside the untracked scan loop so its
    /// extra state does not change the register pressure of narrow queries.
    #[inline(never)]
    fn for_each_cached_columns(
        mut archetypes: Archetypes<'_>,
        ids: Q::Ids,
        filters: Filters,
        mut f: impl FnMut(Q::Item<'_>),
    ) {
        while let Some((arch, columns)) = archetypes.next_with_columns() {
            let len = arch.len();
            if len == 0 || !filters.matches(arch) {
                continue;
            }
            let Some(state) = state_with_hints::<Q>(arch, &ids, columns) else {
                continue;
            };
            // SAFETY: the rows match under the validated query borrow.
            unsafe { for_rows::<Q>(state, 0..len, &mut f) };
        }
    }

    /// [`for_each`](Self::for_each) in a world that tracks changes: a
    /// tracked archetype stamps what the query may write, and with an
    /// `Added`/`Changed` filter yields runs of rows instead of all of them.
    ///
    /// Always inlined: `f` must not be handed to a call the compiler can't
    /// see into, or the variables it captures stop living in registers in
    /// the caller's untracked loop too.
    #[inline(always)]
    fn for_each_tracked(&mut self, mut f: impl FnMut(Q::Item<'_>)) {
        let ids = self.ids;
        let filters = self.filters;
        let mut runs = change::Runs::new(self.clock());
        let mut archetypes = self.archetypes();
        while let Some((arch, columns)) = archetypes.next_with_columns() {
            let len = arch.len();
            if len == 0 || !filters.matches_tracked(arch) {
                continue;
            }
            let Some(state) = state_with_hints::<Q>(arch, &ids, columns) else {
                continue;
            };
            let in_runs = arch.tracked() && change::visit::<Q>(arch, &ids, &filters, &mut runs);
            let (mut start, mut end) = (0, len);
            loop {
                if in_runs {
                    match runs.next::<Q>(arch, &ids) {
                        Some(run) => (start, end) = run,
                        None => break,
                    }
                }
                // SAFETY: rows of a matching archetype, under the query's
                // validated borrow.
                unsafe { for_rows::<Q>(state, start..end, &mut f) };
                if !in_runs {
                    break;
                }
            }
        }
    }

    /// Like [`for_each`](Self::for_each), but spread over all CPU cores.
    ///
    /// The matching rows of every archetype are lined up in query order and
    /// cut into chunks of rows, and the chunks run in parallel: one chunk can
    /// hold many small archetypes or part of a big one, so many small
    /// archetypes use every core too. Use it for heavy per-entity work over
    /// many entities; for a few thousand cheap updates, `for_each` is just as
    /// fast. The work decides, not the number of entities: a loop times its
    /// first rows and stays on the calling thread if the rest would take under
    /// about 50 µs, or 150 µs for up to 512 entities. So 500 enemies that think
    /// for 3.5 µs each use every core, and 10,000 positions that move don't.
    ///
    /// The calling thread works on the loop too, and others help as they wake
    /// up. While other programs keep the cores busy, loops of less than about
    /// 8 ms stay on the calling thread: a thread that loses its core in the
    /// middle of a chunk would hold up the whole loop.
    ///
    /// `f` can't capture `&mut` state (it runs on many threads at once). To
    /// spawn or despawn, collect what you need and use commands afterwards.
    ///
    /// Which entities run together, on which thread and in what order is not
    /// fixed. Even the choice between one thread and many depends on measured
    /// time, so it can change from run to run. Side effects that depend on order (pushing into a
    /// shared `Vec`, summing floats into shared state) are not reproducible;
    /// per-entity results, the positions of
    /// [`par_for_each_indexed`](Self::par_for_each_indexed) and the order of
    /// [`par_collect_into`](Self::par_collect_into) are.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Vel(f32);
    /// let mut world = World::new();
    /// world.spawn_batch((0..100_000).map(|i| (Pos(i as f32), Vel(1.0))));
    ///
    /// world.query::<(&mut Pos, &Vel)>().par_for_each(|(p, v)| p.0 += v.0);
    /// ```
    #[cfg(feature = "parallel")]
    pub fn par_for_each(&mut self, f: impl Fn(Q::Item<'_>) + Send + Sync) {
        // `move`, not a borrow of `f`: see `ParWork::visit_shared`.
        self.par_for_each_indexed(move |_, item| f(item));
    }

    /// Like [`par_for_each`](Self::par_for_each), but also passes each
    /// entity's position in the query, `0..count()`, in the same order as
    /// [`for_each`](Self::for_each) and [`iter`](Self::iter).
    ///
    /// Use it to fill a buffer from all cores: every entity writes its own
    /// slot, so the result comes out in a stable order, whichever threads
    /// ran it (see [`par_for_each`](Self::par_for_each) for what isn't fixed).
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// use std::sync::atomic::{AtomicU32, Ordering};
    ///
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// let mut world = World::new();
    /// world.spawn_batch((0..10_000).map(|i| (Pos(i as f32),)));
    ///
    /// let mut query = world.query::<&Pos>();
    /// let out: Vec<AtomicU32> = (0..query.count()).map(|_| AtomicU32::new(0)).collect();
    /// query.par_for_each_indexed(|i, p| out[i].store(p.0 as u32 * 2, Ordering::Relaxed));
    /// assert_eq!(out[1234].load(Ordering::Relaxed), 2468);
    /// ```
    #[cfg(feature = "parallel")]
    pub fn par_for_each_indexed(&mut self, f: impl Fn(usize, Q::Item<'_>) + Send + Sync) {
        let plan = self.par_plan();
        self.par_run(plan, f);
    }

    /// Lines up the matching rows of every archetype for a parallel loop, in
    /// the order of [`for_each`](Self::for_each), and decides how to split
    /// them. As in `for_each`, stamps are written and row filters are read
    /// here, on the calling thread, before any row is shared.
    ///
    /// Takes the world's plan storage; [`par_run`](Self::par_run) returns it.
    #[cfg(feature = "parallel")]
    fn par_plan(&mut self) -> Plan {
        let mut tasks = self.world.par_plan.take();
        let ids = self.ids;
        let filters = self.filters;
        let mut runs = change::Runs::new(self.clock());
        let tracking = self.tracking();
        let (mut total, mut longest) = (0, 0);
        let mut archetypes = self.archetypes();
        let cached_columns = archetypes.columns.is_some();
        while let Some((arch_index, arch)) = archetypes.next_indexed() {
            let len = arch.len();
            if len == 0 || !filters.matches(arch) {
                continue;
            }
            // `Q::state` is `Some` exactly when every required component is
            // here (`QueryData`'s contract): check that without resolving
            // columns, which `ParWork::visit` does once per chunk.
            if !cached_columns {
                let mut has_required = true;
                Q::access(&ids, &mut |id, _, required| has_required &= !required || arch.has(id));
                if !has_required {
                    continue;
                }
            }
            let match_ordinal = archetypes.next_column - 1;
            let mut push = |start: usize, end: usize| {
                tasks.push(ParTask {
                    arch: arch_index,
                    match_ordinal,
                    start,
                    end,
                    base: total,
                });
                total += end - start;
                longest = longest.max(end - start);
            };
            if tracking && arch.tracked() && change::visit::<Q>(arch, &ids, &filters, &mut runs) {
                while let Some((start, end)) = runs.next::<Q>(arch, &ids) {
                    push(start, end);
                }
            } else {
                push(0, len);
            }
        }
        // About 4 chunks per thread, but at least `PAR_MIN_CHUNK` rows so
        // cheap loops stay vectorized and scheduling stays negligible. Heavy
        // rows get smaller chunks once they are timed.
        // A loop this short is one chunk with any number of threads: asking
        // for the number would start the thread pool for nothing.
        let threads = if total <= PAR_MIN_CHUNK {
            1
        } else {
            crate::par::threads().max(1)
        };
        let chunk = (total / (threads * 4)).clamp(PAR_MIN_CHUNK, PAR_MAX_CHUNK);
        // The first rows are timed to decide whether to share the others out
        // and in which pieces: by the work measured, not by how many rows
        // there are (see `Plan::run_serial_part`). The web has no clock:
        // there one chunk, and rows of small archetypes only (none bigger
        // than `PAR_MIN_CHUNK`), run here, and others on all threads.
        let web = cfg!(target_family = "wasm");
        let serial = web && (total <= chunk || longest <= PAR_MIN_CHUNK);
        Plan {
            tasks,
            cached_columns,
            total,
            chunk: (!serial).then_some(chunk),
            probe: !web,
        }
    }

    #[cfg(feature = "parallel")]
    fn par_work<'p>(&'p self, plan: &'p Plan) -> ParWork<'p, Q> {
        // No archetype or cache entry changes between planning and running.
        let columns = if plan.cached_columns {
            let key = cache::signature::<Q>(&self.ids, &self.filters);
            self.world.query_matches.column_rows(&key)
        } else {
            None
        };
        ParWork {
            archetypes: &self.world.archetypes,
            tasks: &plan.tasks,
            columns,
            ids: self.ids,
        }
    }

    /// Calls `f(i, item)` for every position `i` of `plan`, on all cores if
    /// the plan has a chunk size, then gives the plan storage back to the world.
    #[cfg(feature = "parallel")]
    fn par_run(&mut self, plan: Plan, f: impl Fn(usize, Q::Item<'_>) + Send + Sync) {
        let work = self.par_work(&plan);
        let total = plan.total;
        // SAFETY: the plan was built under this query's world borrow, whose
        // access was validated; the serial part runs before the parallel one.
        let parallel = plan.run_serial_part(|lo, hi| unsafe { work.visit_shared(lo, hi, &f) });
        if let Some((from, chunk)) = parallel {
            let chunks = (total - from).div_ceil(chunk);
            let tally = crate::par::LoopTally::start();
            let one = |c: usize| {
                let lo = from + c * chunk;
                // SAFETY: as above; chunks are disjoint ranges of positions,
                // and every position is one row of one archetype.
                tally.count(|| unsafe { work.visit_shared(lo, (lo + chunk).min(total), &f) });
            };
            crate::par::share(chunks, &one);
            tally.finish();
        }
        self.world.par_plan.give_back(plan.tasks);
    }

    /// Replaces the contents of `out` with `f` of every matching entity,
    /// computed on all cores, in the same order as [`for_each`](Self::for_each).
    /// `out` keeps its memory between calls, so collecting every tick
    /// allocates nothing once it's big enough. If `f` panics, completed results
    /// are dropped and `out` is left empty with its allocation available for reuse.
    ///
    /// The order of `out` is fixed; the threads that call `f`, and the order
    /// of those calls, are not (see [`par_for_each`](Self::par_for_each)).
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// let mut world = World::new();
    /// world.spawn_batch((0..10_000).map(|i| (Pos(i as f32),)));
    ///
    /// let mut doubled = Vec::new();
    /// world.query::<&Pos>().par_collect_into(&mut doubled, |p| p.0 * 2.0);
    /// assert_eq!(doubled[1234], 2468.0);
    /// ```
    #[cfg(feature = "parallel")]
    pub fn par_collect_into<R: Send>(&mut self, out: &mut Vec<R>, f: impl Fn(Q::Item<'_>) -> R + Send + Sync) {
        /// `out`'s buffer, shared with worker threads.
        struct Slots<R>(*mut R);
        impl<R> Clone for Slots<R> {
            fn clone(&self) -> Self {
                *self
            }
        }
        impl<R> Copy for Slots<R> {}
        impl<R> Slots<R> {
            /// A method, so closures capture the whole `Slots` (which is
            /// `Sync`), not its raw pointer field.
            fn at(self, i: usize) -> *mut R {
                // SAFETY (of callers): `i` is within the reserved capacity.
                self.0.wrapping_add(i)
            }
        }
        // SAFETY: each query index is written by exactly one task.
        unsafe impl<R: Send> Send for Slots<R> {}
        unsafe impl<R: Send> Sync for Slots<R> {}

        out.clear();
        let mut plan = self.par_plan();
        let n = plan.total;
        out.reserve(n);
        let slots = Slots(out.as_mut_ptr());
        if !std::mem::needs_drop::<R>() {
            // `move`: `f` lives inside the closure `par_run` borrows, so the
            // compiler sees its captures don't change (see `visit_shared`).
            self.par_run(plan, move |i, item| {
                debug_assert!(i < n);
                // SAFETY: every index in the reserved buffer is written once.
                // On panic these values need no cleanup and `out.len()` stays 0.
                unsafe { slots.at(i).write(f(item)) };
            });
        } else {
            /// Owns only the initialized prefix of a disjoint output range.
            struct Initialized<R> {
                slots: Slots<R>,
                len: usize,
            }
            impl<R> Drop for Initialized<R> {
                fn drop(&mut self) {
                    // SAFETY: only this guard owns these initialized values;
                    // sibling tasks write disjoint ranges. Vec's length is 0.
                    unsafe { std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.slots.at(0), self.len)) };
                }
            }

            // Return ownership of completed ranges through `join`: if either
            // branch panics, rayon waits for its sibling and drops its result.
            // No shared counter, bitmap, or per-call allocation is needed.
            // `fill` covers positions `start..start + len`; `leaf` fills a
            // range that is at most one chunk long, recording each write.
            fn fill<R: Send>(
                mut initialized: Initialized<R>,
                start: usize,
                len: usize,
                chunk: usize,
                leaf: &(impl Fn(usize, usize, &mut Initialized<R>) + Sync),
            ) -> Initialized<R> {
                if len > chunk {
                    let mid = (len.div_ceil(chunk) / 2) * chunk;
                    let right = Initialized {
                        slots: Slots(initialized.slots.at(mid)),
                        len: 0,
                    };
                    let (mut left, mut right) = rayon::join(
                        || fill(initialized, start, mid, chunk, leaf),
                        || fill(right, start + mid, len - mid, chunk, leaf),
                    );
                    // Both adjacent ranges are complete; transfer ownership.
                    left.len += right.len;
                    right.len = 0;
                    left
                } else {
                    leaf(start, start + len, &mut initialized);
                    initialized
                }
            }

            // Rayon runs this one, and its caller waits for the pool to wake.
            plan.chunk = plan.chunk.filter(|_| n > PAR_MIN_CHUNK);
            let work = self.par_work(&plan);
            let leaf = |lo: usize, hi: usize, initialized: &mut Initialized<R>| {
                // SAFETY: the plan was built under this query's world borrow,
                // whose access was validated; the serial part and `fill` hand
                // out disjoint ranges, and every position is one row of one
                // archetype. This task exclusively owns the reserved slots
                // past `initialized.len`, `hi - lo` of them, and
                // `visit_collect` counts each write before calling `f` again.
                unsafe { work.visit_collect(lo, hi, &f, initialized.slots.0, &mut initialized.len) }
            };
            // The serial part fills a prefix of `out`, the parallel part the rest.
            let mut initialized = Initialized { slots, len: 0 };
            let parallel = plan.run_serial_part(|lo, hi| leaf(lo, hi, &mut initialized));
            if let Some((from, chunk)) = parallel {
                debug_assert_eq!(initialized.len, from);
                let rest = Initialized {
                    slots: Slots(slots.at(from)),
                    len: 0,
                };
                let tally = crate::par::LoopTally::start();
                let counted =
                    |lo: usize, hi: usize, initialized: &mut Initialized<R>| tally.count(|| leaf(lo, hi, initialized));
                let mut rest = crate::par::run(|| fill(rest, from, n - from, chunk, &counted));
                tally.finish();
                initialized.len += rest.len;
                rest.len = 0;
            }
            debug_assert_eq!(initialized.len, n);
            // All results now belong to `out`; disarm before setting its length.
            initialized.len = 0;
            self.world.par_plan.give_back(plan.tasks);
        }
        // SAFETY: both paths wrote all n slots; unwinding never reaches here.
        unsafe { out.set_len(n) };
    }

    /// An iterator over matching entities, for `map`/`filter`/`sum` and friends.
    ///
    /// Convenient, but several times slower than [`for_each`](Self::for_each)
    /// on tight math loops (the compiler can't vectorize across archetypes).
    /// Use `for_each` for per-tick simulation work.
    pub fn iter(&mut self) -> QueryIter<'_, Q> {
        let ids = self.ids;
        let filters = self.filters;
        let clock = self.clock();
        let tracking = self.tracking();
        QueryIter {
            archetypes: self.archetypes(),
            ids,
            filters,
            state: None,
            row: 0,
            len: 0,
            clock,
            tracking,
            filtered: None,
            _q: PhantomData,
        }
    }

    /// Number of matching entities. It doesn't visit them one by one, except
    /// to test [`Added`](crate::Added) and [`Changed`](crate::Changed)
    /// filters, and it doesn't count as a change to anything.
    pub fn count(&mut self) -> usize {
        let ids = self.ids;
        let filters = self.filters;
        if !self.tracking() {
            return self
                .archetypes()
                .filter(|a| !a.is_empty() && filters.matches(a) && Q::state(a, &ids).is_some())
                .map(|a| a.len())
                .sum();
        }
        let mut rows = RowFilter::new(self.clock());
        self.archetypes()
            .filter(|a| !a.is_empty() && filters.matches(a) && Q::state(a, &ids).is_some())
            .map(|a| {
                if a.tracked() {
                    change::count(a, &filters, &mut rows)
                } else {
                    a.len()
                }
            })
            .sum()
    }

    /// Whether no entity matches. It stops at the first one and, like
    /// [`count`](Self::count), doesn't count as a change to anything.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Enemy;
    ///
    /// let mut world = World::new();
    /// assert!(world.query::<&Enemy>().is_empty());
    /// world.spawn((Enemy,));
    /// assert!(!world.query::<&Enemy>().is_empty());
    /// ```
    pub fn is_empty(&mut self) -> bool {
        let ids = self.ids;
        let filters = self.filters;
        let clock = self.clock();
        let tracking = self.tracking();
        !self.archetypes().any(|a| {
            !a.is_empty()
                && filters.matches(a)
                && Q::state(a, &ids).is_some()
                && (!tracking || !a.tracked() || change::count_at_most(a, &filters, clock, 1) > 0)
        })
    }

    /// Shows `f` the matching entities in the order that
    /// [`for_each`](Self::for_each) visits them, a run at a time: those of one
    /// run have the same components. For queries without
    /// [`Added`](crate::Added) and [`Changed`](crate::Changed) filters.
    #[doc(hidden)]
    pub fn entity_runs(&mut self, mut f: impl FnMut(&[Entity])) {
        let ids = self.ids;
        let filters = self.filters;
        for arch in self.archetypes() {
            if !arch.is_empty() && filters.matches(arch) && Q::state(arch, &ids).is_some() {
                f(&arch.entities);
            }
        }
    }

    /// The query's item for one entity, or `None` if it's dead or doesn't match.
    pub fn get(&mut self, e: Entity) -> Option<Q::Item<'_>> {
        let ids = self.ids;
        let filters = self.filters;
        let loc = self.world.entities.get(e)?;
        let arch = &self.world.archetypes[loc.archetype as usize];
        if !filters.matches(arch) {
            return None;
        }
        let state = Q::state(arch, &ids)?;
        if self.tracking()
            && arch.tracked()
            && !change::visit_row::<Q>(arch, &ids, &filters, self.clock(), loc.row as usize)
        {
            return None;
        }
        Some(unsafe { Q::fetch(state, loc.row as usize) })
    }

    /// The item of the only matching entity: for the things a game has one
    /// of, such as the player or the camera's target. `Err` says whether
    /// none matched or several did.
    ///
    /// It ends the query, so the item can be kept for as long as the world
    /// stays borrowed.
    ///
    /// ```
    /// # use ponko_ecs::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Player;
    /// let mut world = World::new();
    /// assert_eq!(world.query::<&Pos>().single().err(), Some(SingleError::NoEntities));
    /// world.spawn((Pos(1.0), Player));
    /// world.spawn((Pos(2.0),));
    ///
    /// let pos = world.query::<&mut Pos>().filter::<With<Player>>().single().unwrap();
    /// pos.0 += 10.0;
    /// assert_eq!(world.query::<&Pos>().single().err(), Some(SingleError::MultipleEntities));
    /// ```
    ///
    /// Nothing counts as changed when it returns `Err`. With `Ok`, a
    /// `&mut T` in the query counts as a change, as in every query.
    ///
    /// # Errors
    /// If no entity matches, or more than one does.
    pub fn single(mut self) -> Result<Q::Item<'w>, SingleError>
    where
        Q: 'w,
    {
        let ids = self.ids;
        let filters = self.filters;
        let clock = self.clock();
        let tracking = self.tracking();
        // One pass over the archetypes the query matches (through the
        // world's index where it applies), stopping at a second match.
        let index = single_archetype::<Q>(self.archetypes(), &ids, &filters, tracking, clock)?;
        // The query is over: what it borrowed of the world goes to the
        // item, read from the one archetype that holds it.
        let world: &'w World = self.world;
        let mut matches = QueryIter::<'w, Q> {
            archetypes: Archetypes::new(&world.archetypes, None, index, None),
            ids,
            filters,
            state: None,
            row: 0,
            len: 0,
            clock,
            tracking,
            filtered: None,
            _q: PhantomData,
        };
        matches.next().ok_or(SingleError::NoEntities)
    }
}

/// The world's index of the archetype that holds the query's only match,
/// for [`Query::single`] and [`ViewQuery::single`](crate::ViewQuery::single).
/// It stops at a second match.
pub(crate) fn single_archetype<Q: QueryData>(
    mut archetypes: Archetypes<'_>,
    ids: &Q::Ids,
    filters: &Filters,
    tracking: bool,
    clock: Clock,
) -> Result<usize, SingleError> {
    let mut found = None;
    while let Some((index, arch)) = archetypes.next_indexed() {
        if arch.is_empty() || !filters.matches(arch) || Q::state(arch, ids).is_none() {
            continue;
        }
        let matches = if tracking && arch.tracked() {
            change::count_at_most(arch, filters, clock, 2)
        } else {
            arch.len().min(2)
        };
        match (matches, found) {
            (0, _) => {}
            (1, None) => found = Some(index),
            _ => return Err(SingleError::MultipleEntities),
        }
    }
    found.ok_or(SingleError::NoEntities)
}

/// Why [`Query::single`] has no item: the query didn't match exactly one
/// entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SingleError {
    /// No entity matches the query.
    NoEntities,
    /// More than one entity matches the query. The query stops looking at
    /// the second match, so how many match is not known.
    MultipleEntities,
}

impl std::fmt::Display for SingleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SingleError::NoEntities => f.write_str("no entity matches the query"),
            SingleError::MultipleEntities => f.write_str("more than one entity matches the query"),
        }
    }
}

impl std::error::Error for SingleError {}

/// Iterator returned by [`Query::iter`].
pub struct QueryIter<'a, Q: QueryData> {
    pub(crate) archetypes: Archetypes<'a>,
    pub(crate) ids: Q::Ids,
    pub(crate) filters: Filters,
    pub(crate) state: Option<Q::State>,
    pub(crate) row: usize,
    pub(crate) len: usize,
    pub(crate) clock: Clock,
    /// Whether the world tracks any component at all.
    pub(crate) tracking: bool,
    /// The current archetype, when an `Added`/`Changed` filter picks its
    /// rows: they then come in runs, and `len` is the current run's end.
    pub(crate) filtered: Option<&'a Archetype>,
    pub(crate) _q: PhantomData<&'a mut Q>,
}

impl<'a, Q: QueryData> Iterator for QueryIter<'a, Q> {
    type Item = Q::Item<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(state) = self.state
                && self.row < self.len
            {
                let row = self.row;
                self.row += 1;
                return Some(unsafe { Q::fetch(state, row) });
            }
            if let Some(arch) = self.filtered {
                // The next run starts at or after the end of this one.
                match change::next_run::<Q>(arch, self.ids, self.filters, self.clock, self.len) {
                    Some((start, end)) => {
                        self.row = start;
                        self.len = end;
                        continue;
                    }
                    None => self.filtered = None,
                }
            }
            let (arch, columns) = self.archetypes.next_with_columns()?;
            self.state = if arch.is_empty() || !self.filters.matches(arch) {
                None
            } else {
                state_with_hints::<Q>(arch, &self.ids, columns)
            };
            self.row = 0;
            self.len = arch.len();
            if self.tracking
                && arch.tracked()
                && self.state.is_some()
                && change::enter::<Q>(arch, self.ids, self.filters, self.clock)
            {
                // The rows come from runs.
                self.filtered = Some(arch);
                self.len = 0;
            }
        }
    }
}

#[cfg(all(test, feature = "parallel"))]
mod par_plan_tests {
    use super::*;
    use crate::{Changed, Component};

    #[derive(Component)]
    struct Value(u32);

    #[test]
    fn workers_resolve_cached_columns_under_the_live_world_borrow() {
        #[derive(Component)]
        struct Tag<const N: u8>;

        let mut world = World::new();
        let mut policy = QueryCachePolicy::new();
        policy.min_archetypes = 1;
        world.set_query_cache_policy(policy);
        let mut entities = Vec::new();
        for i in 0..8 {
            let entity = world.spawn((
                Tag::<0>, Tag::<1>, Tag::<2>, Tag::<3>, Tag::<4>, Tag::<5>, Tag::<6>, Tag::<7>, Tag::<8>, Tag::<9>,
                Tag::<10>, Tag::<11>,
            ));
            world.insert(entity, Tag::<12>);
            world.insert(entity, Tag::<13>);
            world.insert(entity, Tag::<14>);
            world.insert(entity, Tag::<15>);
            world.insert(entity, Value(i));
            entities.push(entity);
        }

        let mut query = world.query::<&mut Value>().cached();
        let mut plan = query.par_plan();
        assert!(plan.cached_columns);
        // Bypass wall-clock sampling so the worker path runs even for this
        // small fixture and under an instrumented build.
        plan.chunk = Some(1);
        plan.probe = false;
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        pool.install(|| {
            query.par_run(plan, |i, value| {
                assert!(rayon::current_thread_index().is_some());
                assert_eq!(value.0, i as u32);
                value.0 += 10;
            })
        });
        for (i, entity) in entities.into_iter().enumerate() {
            assert_eq!(world.get::<Value>(entity).unwrap().0, i as u32 + 10);
        }
    }

    /// A tracked world where every other row changed since the returned
    /// tick: a `Changed` query plans one entry per changed row.
    fn many_runs(rows: u32) -> (World, Tick) {
        let mut w = World::new();
        w.track_changes::<Value>();
        let entities: Vec<Entity> = (0..rows).map(|i| w.spawn((Value(i),))).collect();
        let seen = w.advance_change_tick();
        for e in entities.iter().step_by(2) {
            w.get_mut::<Value>(*e).unwrap().0 += 1;
        }
        w.advance_change_tick();
        (w, seen)
    }

    /// Runs the serial part of a plan of `total` rows on a clock that says
    /// `ns(rows run)` nanoseconds; returns how many rows ran here and where
    /// the parallel part starts and its chunk size, if any.
    #[cfg(not(miri))]
    fn serial_part_on(total: usize, strained: bool, ns: impl Fn(usize) -> u128) -> (usize, Option<(usize, usize)>) {
        let plan = Plan {
            tasks: Vec::new(),
            cached_columns: false,
            total,
            chunk: Some(PAR_MIN_CHUNK),
            probe: true,
        };
        let rows = std::cell::Cell::new(0);
        let part = plan.run_serial_part_timed(
            |lo, hi| {
                assert_eq!(lo, rows.get(), "the serial part runs in order");
                rows.set(hi);
            },
            || ns(rows.get()),
            || strained,
        );
        (rows.get(), part)
    }

    #[cfg(not(miri))]
    fn serial_part(total: usize, ns: impl Fn(usize) -> u128) -> (usize, Option<(usize, usize)>) {
        serial_part_on(total, false, ns)
    }

    #[test]
    #[cfg(not(miri))]
    fn a_cheap_loop_over_one_big_archetype_stays_on_the_calling_thread() {
        // 0.2 ns a row (a vectorized `pos += vel * dt`): 200,000 rows take 40 µs.
        assert_eq!(serial_part(200_000, |rows| rows as u128 / 5), (200_000, None));
        // 4 ns a row: 10,000 rows take 40 µs, though the first rows are
        // already long enough to time.
        assert_eq!(serial_part(10_000, |rows| rows as u128 * 4), (10_000, None));
    }

    #[test]
    #[cfg(not(miri))]
    fn a_heavy_loop_goes_parallel_after_its_first_timed_rows() {
        // 25 ns a row: 64 rows project 2.5 ms, 8 were too few for the clock.
        assert_eq!(
            serial_part(100_000, |rows| rows as u128 * 25),
            (64, Some((64, PAR_MIN_CHUNK)))
        );
        // 3 ns a row over 100,000 rows (300 µs): the first rows take too
        // few ticks of the clock to go by, a chunk is over the budget.
        assert_eq!(
            serial_part(100_000, |rows| rows as u128 * 3),
            (PAR_MIN_CHUNK, Some((PAR_MIN_CHUNK, PAR_MIN_CHUNK)))
        );
    }

    #[test]
    #[cfg(not(miri))]
    fn a_few_hundred_heavy_rows_are_shared_out_in_small_pieces() {
        // 3.5 µs a row: 7 of them to a piece of 25 µs.
        assert_eq!(serial_part(500, |rows| rows as u128 * 3_500), (8, Some((8, 7))));
        // A piece is a row at least.
        assert_eq!(serial_part(20, |rows| rows as u128 * 80_000), (8, Some((8, 1))));
        // 105 µs in all: over by the time the others are awake.
        assert_eq!(serial_part(300, |rows| rows as u128 * 350), (300, None));
        assert_eq!(serial_part(8, |rows| rows as u128 * 80_000), (8, None));
    }

    #[test]
    #[cfg(not(miri))]
    fn on_a_busy_machine_only_long_loops_are_shared_out() {
        let heavy = |rows| rows as u128 * 3_500;
        assert_eq!(serial_part_on(1_000, true, heavy), (1_000, None));
        assert_eq!(serial_part_on(5_000, true, heavy), (8, Some((8, 7))));
    }

    #[test]
    #[cfg(not(miri))]
    fn rows_too_quick_for_the_clock_are_timed_for_a_whole_chunk() {
        // 1 ns a row: the first rows read as a tick or two of the clock,
        // which would project 1,000,000 rows to over the budget; a chunk
        // projects them correctly (1 ms, so parallel).
        assert_eq!(
            serial_part(1_000_000, |rows| rows as u128),
            (PAR_MIN_CHUNK, Some((PAR_MIN_CHUNK, PAR_MIN_CHUNK)))
        );
        // 0.02 ns a row, as the clock might read it after the first rows:
        // 42 ns for 64 rows. Not trusted: the chunk decides (serial).
        assert_eq!(
            serial_part(1_000_000, |rows| if rows <= 64 { 42 } else { rows as u128 / 50 }),
            (1_000_000, None)
        );
    }

    #[test]
    fn plan_storage_shrinks_after_a_burst_of_many_runs() {
        let runs = 4 * PAR_PLAN_RETAIN;
        let (mut w, seen) = many_runs(2 * runs as u32);
        w.query::<&Value>()
            .filter::<Changed<Value>>()
            .since(seen)
            .par_for_each(|v| assert!(v.0 % 2 == 1));
        let big = w.par_plan.capacity();
        assert!(big >= runs, "one entry per run: {big}");
        // A whole window of small plans (the burst's own window ends first)
        // gives the storage back.
        for _ in 0..2 * PAR_PLAN_SHRINK_WINDOW {
            w.query::<&Value>().par_for_each(|v| {
                std::hint::black_box(v.0);
            });
        }
        let small = w.par_plan.capacity();
        assert!(small <= PAR_PLAN_RETAIN, "{big} entries shrank to {small}");
        assert!(small >= 1, "the storage stays usable");
    }

    #[test]
    fn plan_storage_of_a_steady_size_is_kept() {
        let (mut w, seen) = many_runs(2 * 4 * PAR_PLAN_RETAIN as u32);
        let q = |w: &mut World| {
            w.query::<&Value>()
                .filter::<Changed<Value>>()
                .since(seen)
                .par_for_each(|v| assert!(v.0 % 2 == 1));
        };
        q(&mut w);
        let capacity = w.par_plan.capacity();
        let buffer = w.par_plan.tasks.as_ptr();
        for _ in 0..3 * PAR_PLAN_SHRINK_WINDOW {
            q(&mut w);
        }
        assert_eq!(w.par_plan.capacity(), capacity);
        assert_eq!(w.par_plan.tasks.as_ptr(), buffer);
    }
}
