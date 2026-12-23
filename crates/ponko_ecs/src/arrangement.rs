//! A world's arrangement: what a save of its values leaves out and a copy
//! of the world in another process needs to go on exactly as the original
//! does. [`World::save_arrangement`] writes it as bytes,
//! [`World::restore_arrangement`] puts it onto a world that holds the same
//! entities (loaded from a save of their values).
//!
//! It holds:
//!
//! - **The archetype slots**: which component set each slot holds (by
//!   component name, as ids differ between processes), which are dead, and
//!   the bookkeeping that decides which slot the next new archetype takes.
//!   Queries visit archetypes in slot order.
//! - **The rows**: the entities of each archetype in row order. Queries
//!   visit an archetype's entities in row order.
//! - **The entity allocator**: every slot's generation, the free list, and
//!   the ids command buffers will get. The next spawns get the same ids.
//!
//! Derived entities ([`World::spawn_derived`]) aren't in it: each world has
//! its own.
//!
//! A deterministic simulation that only reads entities through queries
//! and handles, and is copied with this and a save of every value, visits
//! the same entities in the same order and spawns the same ids as the
//! original: what a peer joining a lockstep session needs.

use std::collections::HashMap;
use std::fmt;

use crate::entity::{Derived, Entities, Entity, IdsState};
use crate::slots::SlotsState;
use crate::storage::{Archetype, ComponentId};
use crate::world::World;

/// The first bytes of an arrangement, then its layout version.
const MAGIC: &[u8; 4] = b"PKAR";
const VERSION: u8 = 1;

/// Why [`World::restore_arrangement`] refused an arrangement. The world is
/// unchanged then.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArrangementError {
    /// The bytes aren't an arrangement this version reads: cut off,
    /// damaged, or of another layout version.
    Damaged,
    /// The arrangement names a component this world never registered.
    /// Register it ([`World::register`]) on every copy before restoring.
    UnknownComponent {
        /// The component's name ([`ComponentInfo::name`](crate::ComponentInfo::name)).
        name: String,
    },
    /// An entity here has other components than in the arranged world:
    /// its values were loaded from a save that left some out.
    OtherComponents {
        /// The entity.
        entity: Entity,
        /// Names of components only one of the two worlds has on it.
        components: Vec<String>,
    },
    /// An entity alive here isn't alive in the arranged world.
    UnknownEntity {
        /// The entity.
        entity: Entity,
    },
}

impl fmt::Display for ArrangementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged => write!(f, "the arrangement is damaged or of another version"),
            Self::UnknownComponent { name } => write!(
                f,
                "the arrangement names component `{name}`, which this world never registered; \
                 register it at startup on every copy"
            ),
            Self::OtherComponents { entity, components } => write!(
                f,
                "entity {entity:?} has other components than in the arranged world ({}); \
                 every component of it must be in the save loaded before",
                components.join(", ")
            ),
            Self::UnknownEntity { entity } => {
                write!(f, "entity {entity:?} is alive here but not in the arranged world")
            }
        }
    }
}

impl std::error::Error for ArrangementError {}

/// Little-endian writer of an arrangement.
pub(crate) struct Out<'a>(pub(crate) &'a mut Vec<u8>);

impl Out<'_> {
    pub(crate) fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub(crate) fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
}

/// Little-endian reader of an arrangement: `None` once it runs out.
pub(crate) struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }
    pub(crate) fn remaining(&self) -> usize {
        self.0.len()
    }
    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    pub(crate) fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }
    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    pub(crate) fn u64(&mut self) -> Option<u64> {
        self.take(8)?.try_into().ok().map(u64::from_le_bytes)
    }
}

/// One archetype slot of an arrangement: dead, or its component names and
/// rows.
struct Table {
    names: Vec<String>,
    rows: Vec<Entity>,
}

/// A live table checked against this world: its component ids, its rows.
type ArrangedTable = (Box<[ComponentId]>, Vec<Entity>);

/// An arrangement read back, not yet checked against a world.
struct Parsed {
    tables: Vec<Option<Table>>,
    slots: SlotsState,
    ids: IdsState,
}

fn parse(bytes: &[u8]) -> Option<Parsed> {
    let mut r = In(bytes);
    if r.take(4)? != MAGIC || r.u8()? != VERSION {
        return None;
    }
    let n = r.u32()? as usize;
    let mut tables = Vec::with_capacity(n.min(r.remaining()));
    for _ in 0..n {
        match r.u8()? {
            0 => tables.push(None),
            1 => {
                let count = r.u16()? as usize;
                let mut names = Vec::with_capacity(count);
                for _ in 0..count {
                    let len = r.u16()? as usize;
                    names.push(String::from_utf8(r.take(len)?.to_vec()).ok()?);
                }
                let count = r.u32()? as usize;
                let mut rows = Vec::with_capacity(count.min(r.remaining() / 8));
                for _ in 0..count {
                    rows.push(Entity::from_bits(r.u64()?));
                }
                tables.push(Some(Table { names, rows }));
            }
            _ => return None,
        }
    }
    let slots = SlotsState::read(&mut r, n)?;
    let ids = Entities::read_ids(&mut r)?;
    (r.remaining() == 0).then_some(Parsed { tables, slots, ids })
}

impl World {
    /// Appends this world's arrangement to `out`: the archetype slots, the
    /// order of the entities in them and the entity allocator, as bytes.
    /// [`restore_arrangement`](Self::restore_arrangement) puts it onto a
    /// copy of this world made from a save of its values (in another
    /// process: component ids may differ, components are named), so that
    /// the copy's queries visit entities in this world's order and its
    /// next spawns get this world's ids.
    ///
    /// Components aren't in it: save their values separately (with
    /// reflection, or your own format) and load them with their ids
    /// ([`spawn_at`](Self::spawn_at)) first.
    ///
    /// ```
    /// use ponko_ecs::{Component, World};
    ///
    /// #[derive(Component, Clone, Copy)]
    /// struct Pos(i32);
    ///
    /// let mut world = World::new();
    /// let ids: Vec<_> = (0..4).map(|i| world.spawn((Pos(i),))).collect();
    /// world.despawn(ids[1]);
    ///
    /// // A copy: the same entities with the same ids, spawned in another
    /// // order, as a save of their values loads them.
    /// let mut copy = World::new();
    /// for &e in ids.iter().rev().filter(|&&e| world.is_alive(e)) {
    ///     copy.spawn_at(e, (*world.get::<Pos>(e).unwrap(),));
    /// }
    /// let mut arrangement = Vec::new();
    /// world.save_arrangement(&mut arrangement);
    /// copy.restore_arrangement(&arrangement).unwrap();
    ///
    /// let order = |w: &mut World| w.query::<&Pos>().iter().map(|p| p.0).collect::<Vec<_>>();
    /// assert_eq!(order(&mut copy), order(&mut world));
    /// // The next spawn reuses the slot freed by the despawn, in both.
    /// assert_eq!(copy.spawn((Pos(9),)), world.spawn((Pos(9),)));
    /// ```
    pub fn save_arrangement(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(MAGIC);
        let mut w = Out(out);
        w.u8(VERSION);
        w.u32(self.archetypes.len() as u32);
        for (a, arch) in self.archetypes.iter().enumerate() {
            if self.slots.is_dead(a) || self.slots.apart().contains(&(a as u32)) {
                w.u8(0);
                continue;
            }
            w.u8(1);
            w.u16(arch.ids.len() as u16);
            for id in arch.ids.iter() {
                let name = self.infos[id.index()].name().as_bytes();
                let name = &name[..name.len().min(u16::MAX as usize)];
                w.u16(name.len() as u16);
                w.0.extend_from_slice(name);
            }
            w.u32(arch.entities.len() as u32);
            for e in &arch.entities {
                w.u64(e.to_bits());
            }
        }
        let mut slots = SlotsState::default();
        self.slots.save_state(&mut slots);
        slots.without_apart().write(&mut w);
        self.entities.write_ids(&mut w);
    }

    /// Arranges this world as the world `bytes` were saved from
    /// ([`save_arrangement`](Self::save_arrangement)): the same component
    /// set in every archetype slot, the entities in the same order, the same
    /// ids for the next spawns and command buffers. This world must hold the
    /// same entities with the same components (loaded from a save of that
    /// world); entities the other world has and this one doesn't (left out
    /// of the save) are skipped, and their ids are never handed out here.
    /// Derived entities ([`spawn_derived`](Self::spawn_derived)) are in no
    /// arrangement, and those here stay.
    ///
    /// No hooks run, values and change detection stamps stay; command
    /// buffers recorded before can't spawn after it (as after a
    /// [`reset`](Self::reset)).
    ///
    /// # Errors
    ///
    /// [`ArrangementError`] says what doesn't fit; the world is unchanged
    /// then.
    pub fn restore_arrangement(&mut self, bytes: &[u8]) -> Result<(), ArrangementError> {
        let mut parsed = parse(bytes).ok_or(ArrangementError::Damaged)?;
        // Component names to this world's ids, every table checked first.
        let mut tables: Vec<Option<ArrangedTable>> = Vec::with_capacity(parsed.tables.len());
        let mut sets: HashMap<Box<[ComponentId]>, usize> = HashMap::new();
        for (a, table) in std::mem::take(&mut parsed.tables).into_iter().enumerate() {
            let Some(table) = table else {
                tables.push(None);
                continue;
            };
            let mut ids = Vec::with_capacity(table.names.len());
            for name in table.names {
                let id = self
                    .component_by_name_inner(&name)
                    .ok_or(ArrangementError::UnknownComponent { name })?;
                ids.push(id);
            }
            ids.sort_unstable();
            ids.dedup();
            let ids: Box<[ComponentId]> = ids.into();
            let derived = self.component_id::<Derived>();
            if sets.insert(ids.clone(), a).is_some() || derived.is_some_and(|id| ids.contains(&id)) {
                return Err(ArrangementError::Damaged);
            }
            tables.push(Some((ids, table.rows)));
        }
        if tables
            .iter()
            .enumerate()
            .any(|(a, t)| parsed.slots.is_dead(a) == t.is_some())
        {
            return Err(ArrangementError::Damaged);
        }
        // Every entity here is in one table, with the same components.
        let mut listed = vec![false; self.entities.slots()];
        let mut found = 0;
        for (ids, rows) in tables.iter().flatten() {
            for &e in rows {
                if e.is_derived() {
                    return Err(ArrangementError::Damaged);
                }
                let Some(loc) = self.entities.get(e) else { continue };
                if std::mem::replace(&mut listed[e.index() as usize], true) {
                    return Err(ArrangementError::Damaged);
                }
                found += 1;
                let here = &self.archetypes[loc.archetype as usize].ids;
                if here != ids {
                    let name = |id: &ComponentId| self.infos[id.index()].name().to_string();
                    let mut components: Vec<String> = here
                        .iter()
                        .filter(|id| !ids.contains(id))
                        .chain(ids.iter().filter(|id| !here.contains(id)))
                        .map(name)
                        .collect();
                    components.sort();
                    return Err(ArrangementError::OtherComponents { entity: e, components });
                }
            }
        }
        if found != self.entities.len_shared() {
            let entity = self
                .archetypes
                .iter()
                .flat_map(|a| a.entities.iter())
                .find(|e| !e.is_derived() && !listed[e.index() as usize])
                .copied()
                .expect("invariant: fewer entities listed than alive, so one alive entity isn't listed");
            return Err(ArrangementError::UnknownEntity { entity });
        }
        if let Err(entity) = self.entities.check_ids(&parsed.ids) {
            return Err(ArrangementError::UnknownEntity { entity });
        }
        // Every check passed: nothing below fails.
        self.recorder.note(|l| l.structural = true);
        let stamp = self.changes.stamp();
        let mut old = std::mem::take(&mut self.archetypes);
        let mut by_ids = std::mem::take(&mut self.archetype_by_ids);
        let none = || Archetype::new(Box::new([]), &[]);
        let mut perm = Vec::new();
        for (a, table) in tables.iter().enumerate() {
            let Some((ids, rows)) = table else {
                self.archetypes.push(none());
                continue;
            };
            let mut arch = match by_ids.remove(ids) {
                Some(i) => std::mem::replace(&mut old[i], none()),
                None => Archetype::new(ids.clone(), &self.infos),
            };
            arch.add_edges.clear();
            arch.remove_edges.clear();
            // New row `i` is the arranged world's row `i`.
            perm.clear();
            perm.extend(rows.iter().filter_map(|&e| self.entities.get(e)).map(|loc| loc.row));
            debug_assert_eq!(perm.len(), arch.len());
            if perm.iter().enumerate().any(|(i, &row)| i as u32 != row) {
                arch.permute(&perm, stamp);
            }
            for (row, &e) in arch.entities.iter().enumerate() {
                self.entities.set(
                    e,
                    crate::entity::Location {
                        archetype: a as u32,
                        row: row as u32,
                    },
                );
            }
            self.archetypes.push(arch);
        }
        // Derived entities stay, in slots after the arranged ones.
        let mut apart = Vec::new();
        for &a in self.slots.apart() {
            let mut arch = std::mem::replace(&mut old[a as usize], none());
            if arch.is_empty() {
                continue;
            }
            arch.add_edges.clear();
            arch.remove_edges.clear();
            let archetype = self.archetypes.len() as u32;
            for (row, &e) in arch.entities.iter().enumerate() {
                let row = row as u32;
                self.entities.set(e, crate::entity::Location { archetype, row });
            }
            apart.push(archetype as usize);
            self.archetypes.push(arch);
        }
        // What is left of the old layout is empty.
        drop(old);
        for (a, table) in tables.iter().enumerate() {
            if let Some((ids, _)) = table {
                self.archetype_by_ids.insert(ids.clone(), a);
                if self.hooked {
                    self.hooks.archetype_created(a, ids);
                }
            }
        }
        self.slots.restore_state(&parsed.slots);
        for (a, _) in tables.iter().enumerate().filter(|(_, table)| table.is_some()) {
            let has_rows = !self.archetypes[a].is_empty();
            self.slots.set_occupied(a, has_rows);
        }
        for a in apart {
            let ids = self.archetypes[a].ids.clone();
            if self.hooked {
                self.hooks.archetype_created(a, &ids);
            }
            self.archetype_by_ids.insert(ids, a);
            self.slots.created(a);
            self.slots.set_apart(a);
            self.slots.filled(a);
        }
        self.query_matches.forget_layout();
        self.forget_bundles();
        self.new_layout();
        self.entities.restore_ids(&parsed.ids);
        Ok(())
    }
}
