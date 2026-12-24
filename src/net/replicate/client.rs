//! The client's side: decoding the server's state packets into this world
//! (spawning, updating and despawning [`Replica`] entities), keeping the
//! records deltas refer to, answering with acknowledgements and inputs,
//! and showing interpolated kinds a little in the past.

use std::collections::BTreeMap;

use ponko_ecs::{Entity, World};

use super::bits::{BitReader, BitWriter};
use super::inputs::InputStream;
use super::kinds::Kind;
use super::wire::{self, ACK_WORDS, HISTORY, MAX_IDS, Meta, View};
use super::{ClientStats, NetId, Replica};
use crate::net::{
    NetMessages, PeerId,
    parts::{ClockSync, seq_diff, seq_newer},
};

/// The most destroys one packet may carry (the server sends at most 64).
const MAX_DESTROYS: u64 = 1024;

/// In how many packets a client acknowledges a state packet.
const ACK_REPEATS: usize = 8;

/// Despawns of ids unknown here that are remembered at most.
const MAX_UNBORN: usize = 4096;

/// Packet 0, [widened](Client::widen).
const FIRST: u64 = 1 << 32;

/// An id without a record yet.
const NO_ROW: u32 = u32::MAX;

/// One id as this client knows it.
#[derive(Clone, Copy, Default)]
struct Slot {
    entity: Option<Entity>,
    present: u64,
    meta: Meta,
    mine: bool,
    /// The packet ([widened](Client::widen)) of the newest record or
    /// destroy applied to this id: anything older about it is out of
    /// date. Packets of one tick carry different entities and may arrive
    /// in any order, so this is per id.
    seq: Option<u64>,
}

impl Slot {
    /// The component its entity has.
    fn replica(&self, id: u32) -> Replica {
        Replica {
            id: NetId(id),
            owner: self.meta.owner,
            epoch: self.meta.epoch,
            mine: self.mine,
        }
    }
}

/// Moves a mask of the packets before the newest one on to a packet `ahead`
/// (at least 1) newer, which came after the one it was about.
fn move_mask(mask: &mut [u64; ACK_WORDS], ahead: u64) {
    let (words, bits) = ((ahead / 64) as usize, ahead % 64);
    for i in (0..ACK_WORDS).rev() {
        let from = |back: usize| i.checked_sub(words + back).map_or(0, |at| mask[at]);
        let carried = if bits == 0 { 0 } else { from(1) >> (64 - bits) };
        mask[i] = (from(0) << bits) | carried;
    }
    // The one that was the newest.
    let was = ahead as usize - 1;
    if let Some(word) = mask.get_mut(was / 64) {
        *word |= 1u64 << (was % 64);
    }
}

/// Takes `e` away; a prefab, also one from a level's file, joins `gone`,
/// because its parts go too.
fn despawn(world: &mut World, e: Entity, meta: Meta, gone: &mut Vec<Entity>) {
    if meta.prefab == 0 && world.get::<crate::scene::PrefabParts>(e).is_none() {
        world.despawn(e);
    } else {
        gone.push(e);
    }
}

/// Whether `e` is the entity replication spawned for net id `id`. After a
/// level was loaded the same handle may be one of the level's own entities.
fn is_replica(world: &World, e: Entity, id: u32) -> bool {
    world.get::<Replica>(e).is_some_and(|r| r.id == NetId(id))
}

/// One received record of an id, kept as a possible baseline.
#[derive(Clone, Copy, Default)]
struct Hist {
    /// Its packet, [widened](Client::widen).
    seq: u64,
    valid: bool,
    present: u64,
    meta: Meta,
}

/// A record decoded from the packet being read, applied once the whole
/// packet decoded.
struct Pending {
    id: u32,
    row: usize,
    present: u64,
    meta: Meta,
    /// Offset of its words in `Client::decoded_words`.
    at: usize,
}

/// An entity of the server, for the next one.
pub(crate) struct Kept {
    pub(crate) id: u32,
    pub(crate) meta: Meta,
    pub(crate) present: u64,
    pub(crate) words: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct Client {
    /// This client's peer id, from the server's hello.
    pub(crate) me: Option<PeerId>,
    /// The server's tick rate, from its hello.
    pub(crate) hz: f64,
    /// The server accepted this client's declarations.
    pub(crate) joined: bool,
    /// The pieces of a large event that came so far.
    pub(crate) pieces: Vec<u8>,
    /// Why the server (or this client) refused the session.
    pub(crate) error: Option<String>,
    /// Per net id, its row in `slots`, `hist` and `hist_words`, or
    /// [`NO_ROW`]: an id takes memory for its history only once a record of
    /// it came, however high its number.
    rows: Vec<u32>,
    slots: Vec<Slot>,
    hist: Vec<[Hist; HISTORY]>,
    hist_words: Vec<u32>,
    /// The newest state packet applied ([widened](Self::widen)), and which
    /// of the ones before it arrived, the lowest bit for the one right before.
    latest: Option<u64>,
    mask: [u64; ACK_WORDS],
    /// The oldest packet that arrived since each of this client's last
    /// packets, the newest first: acknowledgements get lost too, so each
    /// goes in several.
    unconfirmed: [Option<u64>; ACK_REPEATS],
    /// The low bits of the number of the level these things are in.
    level: u32,
    /// The newest input the server said it applied.
    pub(crate) input_ack: Option<u16>,
    pub(crate) clock: ClockSync,
    /// The newest server tick received.
    pub(crate) server_tick: u64,
    pub(crate) stats: ClientStats,
    /// The world the replicas are in: its id, and how often it was cleared.
    /// Another one (a level was loaded) has none of them, and may use their
    /// ids for its own entities.
    world: Option<(u64, u64)>,
    // Scratch, reused every packet.
    pending: Vec<Pending>,
    decoded_words: Vec<u32>,
    base_words: Vec<u32>,
    destroys: Vec<u32>,
    mine: Vec<Entity>,
    /// Ids despawned before anything else came about them, by the packet
    /// that said so.
    unborn: BTreeMap<u32, u64>,
    /// Ids whose entity is a prefab the engine has yet to spawn.
    awaiting: Vec<u32>,
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub(super) near: super::near::Near,
    writer: BitWriter,
}

impl Client {
    /// Despawns every replica and forgets the session.
    /// The prefabs among them join `gone`.
    pub(crate) fn reset(
        &mut self,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
        gone: &mut Vec<Entity>,
    ) {
        let mut inputs = inputs;
        for (id, slot) in self.entries() {
            if let Some(e) = slot.entity.filter(|&e| is_replica(world, e, id)) {
                if slot.mine
                    && let Some(i) = inputs.as_deref_mut()
                {
                    i.client_release(world, e);
                }
                despawn(world, e, slot.meta, gone);
            }
        }
        *self = Self {
            stats: self.stats,
            world: self.world,
            ..Self::default()
        };
        if let Some(i) = inputs {
            i.reset();
        }
    }

    /// [`reset`](Self::reset) for another level of the same session.
    pub(crate) fn leave_level(
        &mut self,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
        gone: &mut Vec<Entity>,
    ) {
        let (joined, me, hz) = (self.joined, self.me, self.hz);
        let clock = std::mem::take(&mut self.clock);
        self.reset(world, inputs, gone);
        *self = Self {
            joined,
            me,
            hz,
            clock,
            ..std::mem::take(self)
        };
    }

    /// This machine has loaded level `number`, whose shared things are
    /// `things`: they are the server's from now on. As the file has them,
    /// they are the baseline of the first differences (packet 0).
    pub(crate) fn begin_level(
        &mut self,
        number: u32,
        things: &[Entity],
        kinds: &[Kind],
        stride: usize,
        world: &mut World,
    ) {
        self.level = number & 15;
        self.world = Some((world.id(), world.clears()));
        for (id, &e) in things.iter().enumerate() {
            let row = self.grow(id as u32, stride);
            let words = &mut self.hist_words[row * HISTORY * stride..][..stride];
            let present = super::kinds::read_all(kinds, world, e, words);
            let seq = FIRST;
            self.hist[row][0] = Hist {
                seq,
                valid: true,
                present,
                meta: Meta::default(),
            };
            self.slots[row] = Slot {
                entity: Some(e),
                present,
                seq: Some(seq),
                ..Slot::default()
            };
            world.insert(e, self.slots[row].replica(id as u32));
        }
    }

    /// Everything that is here, as the server said it last.
    pub(crate) fn kept(&self, stride: usize) -> Vec<Kept> {
        let mut all = Vec::new();
        for (id, slot) in self.entries() {
            if slot.entity.is_none() && !self.awaiting.contains(&id) {
                continue;
            }
            if let Some(row) = self.row(id)
                && let Some(at) = slot.seq.and_then(|seq| self.baseline(row, seq))
            {
                let from = (row * HISTORY + at) * stride;
                all.push(Kept {
                    id,
                    meta: slot.meta,
                    present: slot.present,
                    words: self.hist_words[from..from + stride].to_vec(),
                });
            }
        }
        all
    }

    /// Every id that had a record, with its slot, in the order of the ids.
    fn entries(&self) -> impl Iterator<Item = (u32, &Slot)> {
        let rows = self.rows.iter().enumerate();
        rows.filter_map(|(id, &row)| Some((id as u32, self.slots.get(row as usize)?)))
    }

    /// Puts every replica back after the game replaced the world (it loaded
    /// a level, or cleared it), from the newest record of each: the server
    /// won't send again what doesn't change. The entities now under their
    /// old ids are the game's and stay as they are.
    pub(crate) fn follow_world(
        &mut self,
        kinds: &[Kind],
        stride: usize,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
        arrived: &mut Vec<Entity>,
    ) {
        let now = Some((world.id(), world.clears()));
        if self.world == now {
            return;
        }
        let first = self.world.is_none();
        self.world = now;
        if first {
            return;
        }
        let mut inputs = inputs;
        for id in 0..self.rows.len() as u32 {
            let Some(row) = self.row(id) else { continue };
            let slot = self.slots[row];
            if slot.entity.is_none_or(|e| is_replica(world, e, id)) {
                continue;
            }
            if slot.meta.prefab != 0 {
                self.slots[row].entity = None;
                self.await_prefab(id);
                continue;
            }
            let e = world.spawn((slot.replica(id),));
            self.put(id, e, kinds, stride, world, inputs.as_deref_mut());
            arrived.push(e);
        }
    }

    /// Makes `e` the entity of net id `id`, from the newest record of it.
    /// Without one (it left meanwhile) `e` goes.
    pub(crate) fn put(
        &mut self,
        id: u32,
        e: Entity,
        kinds: &[Kind],
        stride: usize,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
    ) {
        let mut inputs = inputs;
        let predicted = inputs.as_deref().map_or(0, |i| i.predicted());
        let hz = if self.hz > 0.0 { self.hz } else { 60.0 };
        let time = self.server_tick as f64 / hz;
        let Some(row) = self.row(id) else { return };
        let slot = self.slots[row];
        // The newest record applied is the newest one kept.
        let Some(at) = slot.seq.and_then(|seq| self.baseline(row, seq)) else {
            self.slots[row].entity = None;
            world.despawn(e);
            return;
        };
        let from = (row * HISTORY + at) * stride;
        let words = &self.hist_words[from..from + stride];
        world.insert(e, slot.replica(id));
        for (k, kind) in kinds.iter().enumerate() {
            if slot.present & (1 << k) == 0 {
                // In the prefab's file, and taken off on the server since.
                kind.access.remove(world, e);
                continue;
            }
            let value = &words[kind.offset..kind.offset + kind.words()];
            if slot.mine
                && predicted & (1 << k) != 0
                && let Some(i) = inputs.as_deref_mut()
            {
                // From the server's state, with the inputs it hasn't
                // applied: where the prediction was.
                i.client_state(world, e, k, value, self.input_ack, slot.meta.epoch, &mut self.stats);
                continue;
            }
            // Also what is shown a little late is there from the start: a
            // prefab's own value never shows.
            kind.access.write(world, e, value);
            if !slot.mine {
                kind.access.buffer(world, e, time, value);
            }
        }
        self.slots[row].entity = Some(e);
    }

    /// Asks the engine for the prefab of net id `id`.
    fn await_prefab(&mut self, id: u32) {
        if !self.awaiting.contains(&id) {
            self.awaiting.push(id);
        }
    }

    /// The next prefab to spawn: its net id, and its number from 1 on.
    pub(crate) fn next_awaiting(&mut self) -> Option<(u32, u16)> {
        while !self.awaiting.is_empty() {
            let id = self.awaiting.remove(0);
            if let Some(row) = self.row(id)
                && self.slots[row].entity.is_none()
                && self.slots[row].meta.prefab != 0
            {
                return Some((id, self.slots[row].meta.prefab));
            }
        }
        None
    }

    /// Lists our own entities, in the order of the ids.
    pub(crate) fn list_mine(&self, out: &mut Vec<Entity>) {
        out.clear();
        let slots = self.rows.iter().filter_map(|&row| self.slots.get(row as usize));
        out.extend(slots.filter(|s| s.mine).filter_map(|s| s.entity));
    }

    /// The entity replicating net id `id` here, if there is one.
    pub(crate) fn entity(&self, id: NetId) -> Option<Entity> {
        self.slots[self.row(id.0)?].entity
    }

    /// The row of an id that had a record.
    fn row(&self, id: u32) -> Option<usize> {
        let row = self.rows.get(id as usize).copied();
        row.filter(|&row| row != NO_ROW).map(|row| row as usize)
    }

    /// The row of `id`, a new one if it had no record yet.
    fn grow(&mut self, id: u32, stride: usize) -> usize {
        if let Some(row) = self.row(id) {
            return row;
        }
        let row = self.slots.len();
        if id as usize >= self.rows.len() {
            self.rows.resize(id as usize + 1, NO_ROW);
        }
        self.rows[id as usize] = row as u32;
        self.slots.push(Slot::default());
        self.hist.push([Hist::default(); HISTORY]);
        self.hist_words.resize((row + 1) * HISTORY * stride, 0);
        row
    }

    /// A packet's 16-bit sequence as a 64-bit one that never wraps: the
    /// one nearest the newest packet received. Packets of the same number
    /// 65536 apart then stay apart.
    fn widen(&self, seq: u16) -> u64 {
        match self.latest {
            None => FIRST + u64::from(seq),
            Some(latest) => latest.wrapping_add_signed(i64::from(seq_diff(seq, latest as u16))),
        }
    }

    /// Where the record of row `id` from packet `seq` is in its history ring,
    /// if it is still kept.
    fn baseline(&self, id: usize, seq: u64) -> Option<usize> {
        let ring = self.hist.get(id)?;
        (0..HISTORY).find(|&i| ring[i].valid && ring[i].seq == seq)
    }

    /// Keeps the decoded record at `at` as a possible baseline of row `id`, in
    /// place of its oldest one. The ring keeps the newest records, however
    /// late they arrive: the server names only recent ones.
    fn remember(&mut self, id: usize, seq: u64, present: u64, meta: Meta, at: usize, stride: usize) {
        let ring = &self.hist[id];
        if self.baseline(id, seq).is_some() {
            return; // a repeated packet
        }
        let i = match (0..HISTORY).find(|&i| !ring[i].valid) {
            Some(free) => free,
            None => {
                let oldest = (0..HISTORY).min_by_key(|&i| ring[i].seq).unwrap_or(0);
                if ring[oldest].seq > seq {
                    return; // older than everything kept
                }
                oldest
            }
        };
        self.hist[id][i] = Hist {
            seq,
            valid: true,
            present,
            meta,
        };
        let to = (id * HISTORY + i) * stride;
        self.hist_words[to..to + stride].copy_from_slice(&self.decoded_words[at..at + stride]);
    }

    /// Forgets the entity of row `id`, destroyed in packet `seq`. Its history
    /// stays: a late packet may still name those records as baselines
    /// (records of a later entity with this id have newer sequences).
    fn forget(&mut self, id: usize, seq: u64) {
        self.slots[id] = Slot {
            seq: Some(seq),
            ..Slot::default()
        };
    }

    /// Net id `id`, unknown here, was despawned in packet `seq`: an older
    /// packet that spawns it must not.
    fn never_spawn(&mut self, id: u32, seq: u64) {
        let gone = self.unborn.entry(id).or_insert(seq);
        *gone = seq.max(*gone);
        if self.unborn.len() > MAX_UNBORN
            && let Some(oldest) = self.unborn.iter().min_by_key(|(_, seq)| **seq).map(|(&id, _)| id)
        {
            self.unborn.remove(&oldest);
        }
    }

    /// Whether packet `seq` is newer than everything applied to row `id`.
    fn is_news(&self, id: usize, seq: u64) -> bool {
        self.slots[id].seq.is_none_or(|last| seq > last)
    }

    /// A `STATE` packet. Decodes all of it first: a packet that doesn't
    /// decode (a baseline that's gone, a short packet) changes nothing and
    /// isn't acknowledged, so the server sends its contents again. Of a
    /// late packet, only what is newer than this client's state of each
    /// entity is applied; all of it becomes possible baselines.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn receive_state(
        &mut self,
        bytes: &[u8],
        kinds: &[Kind],
        stride: usize,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
        local_now: f64,
        looks: &mut super::prefabs::Looks,
    ) {
        self.stats.packets_received += 1;
        self.stats.bytes_received += bytes.len() as u64;
        let mut head = BitReader::new(bytes);
        let (kind, level) = (head.read(wire::KIND_BITS), head.read(wire::LEVEL_BITS));
        if level != Some(self.level) {
            self.stats.packets_stale += 1;
            return; // about the level before this one
        }
        let seq = match (kind, head.read(16)) {
            (Some(wire::STATE), Some(seq)) => self.widen(seq as u16),
            _ => {
                self.stats.packets_bad += 1;
                return;
            }
        };
        let late = self.latest.is_some_and(|latest| seq <= latest);
        let told = inputs.as_deref().is_some_and(|i| i.asks_level());
        let Some((tick, input_ack, applied)) = self.decode(bytes, kinds, stride, seq, told) else {
            // A late packet may name baselines this client has moved past:
            // nothing in it is news anyway.
            if late {
                self.stats.packets_stale += 1;
            } else {
                self.stats.packets_bad += 1;
            }
            return;
        };
        // An answer to an input that wasn't made yet says nothing.
        let input_ack = input_ack.filter(|&a| inputs.as_deref().is_none_or(|i| i.made(a)));
        let hz = if self.hz > 0.0 { self.hz } else { 60.0 };
        let remote_time = tick as f64 / hz;
        match self.latest {
            Some(latest) if late => {
                // Late (or repeated): acknowledged, applied only where it
                // is newer than what this client has of an entity.
                self.stats.packets_stale += 1;
                if let Some(bit) = (latest - seq).checked_sub(1).map(|b| b as usize)
                    && let Some(word) = self.mask.get_mut(bit / 64)
                {
                    *word |= 1u64 << (bit % 64);
                }
            }
            latest => {
                self.clock.observe(remote_time, local_now);
                if let Some(latest) = latest {
                    move_mask(&mut self.mask, seq - latest);
                }
                self.latest = Some(seq);
            }
        }
        let oldest = self.unconfirmed[0].get_or_insert(seq);
        *oldest = seq.min(*oldest);
        self.server_tick = self.server_tick.max(tick);
        let mut inputs = inputs;
        if let Some(applied) = applied
            && self.latest == Some(seq)
            && let Some(i) = inputs.as_deref_mut()
        {
            i.told_time(input_ack, applied);
        }
        if let Some(ack) = input_ack
            && self.input_ack.is_none_or(|a| seq_newer(ack, a))
        {
            self.input_ack = Some(ack);
            if let Some(i) = inputs.as_deref_mut() {
                i.client_acked(ack);
            }
        }

        for k in 0..self.destroys.len() {
            let Some(id) = self.row(self.destroys[k]) else {
                // It overtook the spawn, which then comes too late.
                self.never_spawn(self.destroys[k], seq);
                continue;
            };
            let slot = self.slots[id];
            if !self.is_news(id, seq) {
                continue;
            }
            if let Some(e) = slot.entity.filter(|&e| is_replica(world, e, self.destroys[k])) {
                if slot.mine
                    && let Some(i) = inputs.as_deref_mut()
                {
                    i.client_release(world, e);
                }
                despawn(world, e, slot.meta, &mut looks.gone);
                self.stats.despawned += 1;
            }
            self.forget(id, seq);
        }

        let predicted = inputs.as_deref().map_or(0, |i| i.predicted());
        let pending = std::mem::take(&mut self.pending);
        for p in &pending {
            let id = p.row;
            if let Some(gone) = self.unborn.remove(&p.id) {
                self.slots[id].seq = Some(gone);
            }
            if !self.is_news(id, seq) {
                continue;
            }
            let words = &self.decoded_words[p.at..p.at + stride];
            let slot = self.slots[id];
            let mine = self.me.is_some() && p.meta.owner == self.me;
            let replica = Slot {
                meta: p.meta,
                mine,
                ..slot
            }
            .replica(p.id);
            let e = match slot.entity.filter(|&e| is_replica(world, e, p.id)) {
                Some(e) => {
                    if let Some(r) = world.get_mut::<Replica>(e)
                        && *r != replica
                    {
                        *r = replica;
                    }
                    e
                }
                None if p.meta.prefab != 0 => {
                    // The engine spawns the file after this step and puts
                    // the newest record on top.
                    if !self.awaiting.contains(&p.id) {
                        self.stats.spawned += 1;
                    }
                    let s = &mut self.slots[id];
                    (s.entity, s.present, s.meta) = (None, p.present, p.meta);
                    (s.mine, s.seq) = (mine, Some(seq));
                    self.await_prefab(p.id);
                    self.stats.records_applied += 1;
                    continue;
                }
                None => {
                    self.stats.spawned += 1;
                    let e = world.spawn((replica,));
                    looks.arrived.push(e);
                    e
                }
            };
            if slot.mine
                && !mine
                && let Some(i) = inputs.as_deref_mut()
            {
                i.client_release(world, e);
            }
            for (k, kind) in kinds.iter().enumerate() {
                let bit = 1u64 << k;
                let value = &words[kind.offset..kind.offset + kind.words()];
                #[cfg(any(feature = "physics", feature = "physics3d"))]
                if !mine {
                    let record = super::near::Record {
                        present: p.present,
                        words,
                    };
                    if self.near.keeps(e, k, kind, &record, (tick, input_ack)) {
                        if p.present & bit != 0 {
                            kind.access.buffer(world, e, remote_time, value);
                        }
                        continue;
                    }
                }
                #[cfg(any(feature = "physics", feature = "physics3d"))]
                if mine
                    && p.present & bit != 0
                    && slot.entity.is_some()
                    && predicted & p.present != 0
                    && self.near.steers(world, e, kind)
                {
                    continue; // the game puts it where it predicted it
                }
                if p.present & bit == 0 {
                    if slot.present & bit != 0 {
                        kind.access.remove(world, e);
                    }
                    continue;
                }
                if mine {
                    kind.access.unbuffer(world, e);
                    if predicted & bit != 0
                        && let Some(i) = inputs.as_deref_mut()
                    {
                        i.client_state(world, e, k, value, input_ack, p.meta.epoch, &mut self.stats);
                        continue;
                    }
                } else if kind.access.buffer(world, e, remote_time, value) {
                    continue;
                }
                kind.access.write(world, e, value);
            }
            let s = &mut self.slots[id];
            s.entity = Some(e);
            s.present = p.present;
            s.meta = p.meta;
            s.mine = mine;
            s.seq = Some(seq);
            self.stats.records_applied += 1;
        }
        // The records become possible baselines.
        for p in &pending {
            self.remember(p.row, seq, p.present, p.meta, p.at, stride);
        }
        self.pending = pending;
    }

    /// Decodes a whole state packet (number `seq`, unwrapped) into
    /// `pending`, `decoded_words` and `destroys`: the server's tick, the last
    /// input it applied, and as which tick of this game (if it `told`).
    fn decode(
        &mut self,
        bytes: &[u8],
        kinds: &[Kind],
        stride: usize,
        seq: u64,
        told: bool,
    ) -> Option<(u64, Option<u16>, Option<u32>)> {
        let mut r = BitReader::new(bytes);
        if r.read(wire::KIND_BITS)? != wire::STATE {
            return None;
        }
        r.read(wire::LEVEL_BITS + 16)?;
        let tick = r.read_varint()?;
        let input_ack = if r.read_bool()? { Some(r.read(16)? as u16) } else { None };
        let applied = if told { Some(r.read(32)?) } else { None };
        self.pending.clear();
        self.decoded_words.clear();
        self.destroys.clear();
        let destroys = r.read_varint()?;
        if destroys > MAX_DESTROYS {
            return None;
        }
        for _ in 0..destroys {
            let id = u32::try_from(r.read_varint()?).ok().filter(|&id| id < MAX_IDS)?;
            self.destroys.push(id);
        }
        while r.read_bool()? {
            let (id, record, distance) = wire::read_record_head(&mut r)?;
            if id >= MAX_IDS {
                return None;
            }
            let row = self.grow(id, stride);
            let at = self.decoded_words.len();
            self.decoded_words.resize(at + stride, 0);
            // The baseline is copied out first: the history ring and the
            // decoded words both live in `self`.
            let base = if record == wire::DELTA {
                let i = self.baseline(row, seq.checked_sub(u64::from(distance))?)?;
                let h = self.hist[row][i];
                let from = (row * HISTORY + i) * stride;
                self.base_words.clear();
                self.base_words.extend_from_slice(&self.hist_words[from..from + stride]);
                Some((h.present, h.meta))
            } else {
                None
            };
            let base_view = base.map(|(present, meta)| View {
                present,
                meta,
                words: &self.base_words,
            });
            let out = &mut self.decoded_words[at..at + stride];
            let d = wire::read_record_body(&mut r, kinds, record, base_view, out)?;
            if self.pending.iter().any(|p| p.id == id) {
                return None; // one record per id per packet
            }
            self.pending.push(Pending {
                id,
                row,
                present: d.present,
                meta: d.meta,
                at,
            });
        }
        Some((tick, input_ack, applied))
    }

    /// The `CLIENT` packet for this tick: acknowledgements, then inputs
    /// (predicting this tick's input on our own entities first).
    pub(crate) fn send(
        &mut self,
        endpoint: &mut NetMessages,
        world: &mut World,
        inputs: Option<&mut (dyn InputStream + 'static)>,
    ) {
        let w = &mut self.writer;
        w.clear();
        w.write(wire::CLIENT, wire::KIND_BITS);
        w.write(self.level, wire::LEVEL_BITS);
        w.write_bool(self.latest.is_some());
        if let Some(latest) = self.latest {
            w.write(u32::from(latest as u16), 16);
            let oldest = self.unconfirmed.iter().flatten().min().map_or(latest, |&o| o);
            let words = (latest.saturating_sub(oldest) as usize)
                .div_ceil(64)
                .clamp(1, ACK_WORDS);
            w.write(words as u32 - 1, wire::ACK_WORDS_BITS);
            for word in &self.mask[..words] {
                w.write(*word as u32, 32);
                w.write((*word >> 32) as u32, 32);
            }
        }
        self.unconfirmed.rotate_right(1);
        self.unconfirmed[0] = None;
        match inputs {
            Some(i) => {
                self.mine.clear();
                // In the order of the ids.
                let slots = self.rows.iter().filter_map(|&row| self.slots.get(row as usize));
                self.mine.extend(slots.filter(|s| s.mine).filter_map(|s| s.entity));
                i.client_tick(world, &self.mine, w);
            }
            None => w.write_varint(0),
        }
        let bytes = w.finish();
        if endpoint.send_internal(PeerId::HOST, false, bytes.to_vec()).is_ok() {
            self.stats.packets_sent += 1;
            self.stats.bytes_sent += bytes.len() as u64;
        }
    }

    #[cfg(any(feature = "physics", feature = "physics3d"))]
    /// Before the systems of a tick: what the characters at `mine` can touch
    /// is simulated here.
    pub(super) fn reach(&mut self, world: &mut World, reaches: &[super::near::Reach], mine: &[glam::Vec3], dt: f32) {
        let hz = if self.hz > 0.0 { self.hz } else { 60.0 };
        let heard = self.input_ack.map(|ack| super::near::Heard {
            ack,
            tick: self.server_tick,
            hz,
            dt,
        });
        self.near.begin(world, reaches, mine, heard, dt);
    }

    #[cfg(any(feature = "physics", feature = "physics3d"))]
    /// After the systems of a tick, before its input `seq` is made.
    pub(super) fn touched(
        &mut self,
        world: &mut World,
        reaches: (&[super::near::Reach], &[glam::Vec3]),
        kinds: &[Kind],
        stride: usize,
        seq: u16,
        time: (f64, f32),
    ) {
        let mut near = std::mem::take(&mut self.near);
        let news = (seq, self.input_ack, self.server_tick);
        let shown = self.clock.to_remote(time.0);
        near.end(world, reaches, kinds, news, (time.0, time.1, shown), |id| {
            let row = self.row(id.0)?;
            let slot = &self.slots[row];
            let from = (row * HISTORY + self.baseline(row, slot.seq?)?) * stride;
            Some(super::near::Record {
                present: slot.present,
                words: &self.hist_words[from..from + stride],
            })
        });
        self.near = near;
    }

    /// Shows interpolated kinds as they were a little before `local_now`.
    pub(crate) fn sample(&mut self, world: &mut World, kinds: &[Kind], local_now: f64) {
        let Some(remote_now) = self.clock.to_remote(local_now) else {
            return;
        };
        for kind in kinds {
            kind.access.sample(world, remote_now);
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        self.near.fade(world, local_now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_follows_the_newest_packet_across_its_words() {
        let mut mask = [0; ACK_WORDS];
        let mut received = vec![0u64];
        for ahead in [1, 1, 3, 60, 64, 65, 1, 130, 500] {
            move_mask(&mut mask, ahead);
            let latest = received.last().unwrap() + ahead;
            for back in 1..=(ACK_WORDS as u64 * 64) {
                let bit = mask[(back - 1) as usize / 64] >> ((back - 1) % 64) & 1 == 1;
                let came = latest.checked_sub(back).is_some_and(|p| received.contains(&p));
                assert_eq!(bit, came, "{back} before {latest}");
            }
            received.push(latest);
        }
        move_mask(&mut mask, 5000);
        assert_eq!(mask, [0; ACK_WORDS]);
    }

    #[test]
    fn an_id_takes_memory_for_itself_only_however_high_it_is() {
        let mut c = Client::default();
        let last = MAX_IDS - 1;
        let row = c.grow(last, 8);
        assert_eq!(c.grow(last, 8), row, "one row for one id");
        assert_eq!((c.row(last), c.row(0)), (Some(row), None));
        assert_eq!(c.slots.len(), 1);
        assert_eq!(c.hist_words.len(), HISTORY * 8);
        assert_eq!(c.grow(0, 8), 1);
        assert!(c.entity(NetId(0)).is_none() && c.entity(NetId(MAX_IDS)).is_none());
    }
}
