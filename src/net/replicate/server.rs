//! The server's side: which entities replicate (net ids), what each client
//! has acknowledged (baselines), what goes into each client's packets this
//! tick (interest, priority, budget), and what the clients send back
//! (acknowledgements, inputs).

use std::collections::{BTreeMap, VecDeque};

use glam::Vec3;
use ponko_ecs::{ChunkQuery, ComponentId, Entity, Tick, World};

use super::bits::{BitReader, BitWriter};
use super::inputs::InputStream;
use super::kinds::Kind;
use super::pace::Pace;
use super::wire::{self, HISTORY, MAX_PACKET, Marks, Meta, View};
use super::{PeerStats, Replicated, ResendStats};
use crate::net::{
    NetMessages, PeerId,
    parts::{Interest, InterestEntity, InterestViewer},
};

const NONE: u8 = 0;
const CREATING: u8 = 1;
const LIVE: u8 = 2;
const DESTROYING: u8 = 3;

/// Destroy records in one packet at most; the rest go in the next ones.
const MAX_DESTROYS: usize = 64;

/// Every live entity is read again at least once in this many ticks, changed
/// or not: a write the world can't see (through a raw pointer, without
/// `mark_changed`) is still sent, about a second later at 60 Hz.
const SWEEP_TICKS: usize = 64;

/// Resend timeout before the first round trip was measured: 0.2 s.
const FIRST_RESEND_SECONDS: f64 = 0.2;
/// The longest a resend waits, however slow the round trips: 1 s.
const MAX_RESEND_SECONDS: f64 = 1.0;
/// The shortest, in ticks: an acknowledgement takes at least one.
const MIN_RESEND_TICKS: u32 = 2;
/// While no acknowledgement comes back, each resend waits twice as long as
/// the one before, up to this long: 4 s.
const MAX_BACKOFF_SECONDS: f64 = 4.0;
/// The most doublings, so the shift never overflows.
const MAX_BACKOFF_STEPS: u32 = 16;
/// The reordering tolerance shrinks by a tick after this many acknowledged
/// packets without a needless early resend.
const REORDER_DECAY: u32 = 128;

/// A packet is remembered until it is acknowledged, at least this long: 2 s.
const REMEMBER_SECONDS: f64 = 2.0;
/// The longest, on a link with longer round trips: 10 s.
const MAX_REMEMBER_SECONDS: f64 = 10.0;
/// Packets remembered at most (9 MB of state on their way to one client).
/// With that many, nothing is sent until some are acknowledged.
const MAX_REMEMBERED: usize = 8192;
/// Acknowledgements of forgotten packets at most this many ticks apart come
/// from a link that is slow, not from one that was cut.
const LATE_ACKS_APART: u64 = 30;
/// Forgotten packets of which a late acknowledgement is still noticed.
const MAX_FORGOTTEN: usize = 1024;

/// When the server sends unacknowledged records again. All on in a game;
/// tests turn one off to show what it does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResendRules {
    /// A packet that acknowledgements of later packets skip is lost: what
    /// it carried goes again at once, without waiting for the timeout.
    pub(crate) early: bool,
    /// Learn how far the link reorders packets and wait that long before
    /// calling a skipped packet lost.
    pub(crate) reorder: bool,
    /// The timeout doubles with each resend while nothing is acknowledged.
    pub(crate) backoff: bool,
}

impl Default for ResendRules {
    fn default() -> Self {
        Self {
            early: true,
            reorder: true,
            backoff: true,
        }
    }
}

/// A replicated entity, by net id.
#[derive(Clone)]
pub(crate) struct Slot {
    pub(crate) entity: Entity,
    /// Bumped each time the id is given to another entity.
    pub(crate) generation: u32,
    /// The entity exists and is still marked [`Replicated`].
    pub(crate) alive: bool,
    seen: u64,
    pub(crate) present: u64,
    pub(crate) meta: Meta,
    priority: f32,
    global: bool,
    pub(crate) position: Option<Vec3>,
    /// Clients whose view of this id isn't `NONE`: the id is reused only
    /// once this is 0 and the entity is gone.
    known_by: u32,
    /// The tick (`sync_count`) it was last listed in `changed`.
    listed: u64,
}

/// What one client has of one entity.
#[derive(Clone, Copy, Default)]
struct ViewState {
    state: u8,
    generation: u32,
    /// The newest record of it the client acknowledged: the baseline.
    base_seq: u64,
    base_present: u64,
    base_meta: Meta,
    /// The baseline's place among the records sent (see `sent`).
    base_index: u32,
    /// Records of it sent so far (CREATE, FULL or DELTA).
    sent: u32,
    /// Priority accumulated while waiting to be sent.
    acc: f32,
    /// The entity changed, or the baseline did, since its words were last
    /// compared with the baseline: compare them this tick.
    dirty: bool,
    /// Ring of interest this tick, plus 1 (0: out of interest).
    scope: u8,
    /// Due this tick by its ring's rate.
    due: bool,
    /// It changed (or was created, or started despawning) since a record
    /// of it last went out: send it as soon as it is due.
    unsent: bool,
    /// The tick (low 32 bits) a record of it last went out. Until the
    /// client acknowledges one, it is sent again only once the resend
    /// timeout passed since then, not every tick.
    sent_tick: u32,
    /// Waiting to go again because acknowledgements skipped the packet
    /// with its newest record, nothing changed since (an early resend).
    early: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    slot: u32,
    generation: u32,
    index: u32,
    present: u64,
    meta: Meta,
    at: u32,
}

#[derive(Default)]
struct PacketRecord {
    seq: u64,
    /// The tick it was sent, for measuring round trips.
    tick: u64,
    live: bool,
    acked: bool,
    /// Acknowledgements of later packets skipped it: what it carried went
    /// again (an acknowledgement may still come, if it was only late).
    lost: bool,
    /// Its size.
    bytes: usize,
    entries: Vec<Entry>,
    words: Vec<u32>,
    destroys: Vec<(u32, u32)>,
}

/// One client of the server.
pub(crate) struct Conn {
    /// Its connection: a player who comes back is on another.
    pub(crate) link: u64,
    pub(crate) ready: bool,
    pub(crate) rejected: bool,
    /// It is in the level being played, and gets state.
    pub(crate) entered: bool,
    /// The level it was told about, and whether it was told that it began.
    pub(crate) told: Option<u32>,
    pub(crate) started: bool,
    /// Its tick rate.
    pub(crate) hz: f64,
    /// Counts the packets of this level; the low 16 bits travel.
    next_seq: u64,
    views: Vec<ViewState>,
    base_words: Vec<u32>,
    /// What its player may not know of, by id.
    unseen: Vec<bool>,
    /// The packets sent, without gaps, from the oldest not acknowledged yet;
    /// and records to use again.
    records: VecDeque<PacketRecord>,
    spare: Vec<PacketRecord>,
    /// The number and tick of packets forgotten without an acknowledgement.
    forgotten: VecDeque<(u64, u64)>,
    tokens: f64,
    /// How much of the budget its connection takes.
    pace: Pace,
    pub(crate) stats: PeerStats,
    /// The pieces of a large event that came so far.
    pub(crate) pieces: Vec<u8>,
    /// The resend counters (the rest of `ResendStats` is read from the
    /// state below).
    resends: ResendStats,
    pub(crate) viewer: Option<Vec3>,
    /// Where it last looked from, and the tick: a player who died, and owns
    /// nothing for now, still sees what is around that place.
    seen_from: Vec<Vec3>,
    seen_at: u64,
    /// Smoothed round trip in ticks, and its mean deviation (as TCP's
    /// RFC 6298), from the acknowledgements; `None` before the first.
    rtt: Option<(f32, f32)>,
    /// The tick the last acknowledgement of a forgotten packet came.
    late_ack: Option<u64>,
    /// The tick the newest acknowledged packet was sent: unacknowledged
    /// packets sent before it (by more than `reorder`) are lost.
    newest_acked: u64,
    /// Ticks a packet may arrive behind ones sent after it before it counts
    /// as lost: the most seen to arrive late after it was resent.
    reorder: u32,
    /// Packets acknowledged since `reorder` last grew.
    reorder_quiet: u32,
    /// The resend timeout doubled this many times since the last
    /// acknowledgement.
    backoff: u32,
    /// The tick (low 32 bits) it last doubled.
    backed_off_at: u32,
}

impl Conn {
    fn new(link: u64) -> Self {
        Self {
            link,
            ready: false,
            rejected: false,
            entered: false,
            told: None,
            started: false,
            hz: 60.0,
            next_seq: 0,
            views: Vec::new(),
            base_words: Vec::new(),
            unseen: Vec::new(),
            records: VecDeque::new(),
            spare: Vec::new(),
            forgotten: VecDeque::new(),
            tokens: 0.0,
            pace: Pace::default(),
            stats: PeerStats::default(),
            pieces: Vec::new(),
            resends: ResendStats::default(),
            viewer: None,
            seen_from: Vec::new(),
            seen_at: 0,
            rtt: None,
            late_ack: None,
            newest_acked: 0,
            reorder: 0,
            reorder_quiet: 0,
            backoff: 0,
            backed_off_at: 0,
        }
    }

    /// It looks from `position` in tick `now`, and no longer from where it
    /// did before.
    fn look_from(&mut self, position: Vec3, now: u64) {
        if self.seen_at != now {
            self.seen_at = now;
            self.seen_from.clear();
        }
        self.seen_from.push(position);
    }

    /// The resend timeout now: [`resend_ticks`](Self::resend_ticks),
    /// doubled for each resend since the last acknowledgement, at most
    /// [`MAX_BACKOFF_SECONDS`] (or the timeout itself, if that is longer).
    fn timeout_ticks(&self, hz: f64) -> u32 {
        let base = self.resend_ticks(hz);
        let most = ((MAX_BACKOFF_SECONDS * hz).ceil() as u32).max(base);
        base.saturating_mul(1 << self.backoff).min(most)
    }

    /// A resend timeout fired at `tick` (`timeout` ticks long): the next
    /// waits twice as long, unless it already doubled within this timeout.
    fn back_off(&mut self, tick: u32, timeout: u32) {
        if self.backoff == 0 || tick.wrapping_sub(self.backed_off_at) >= timeout {
            self.backoff = (self.backoff + 1).min(MAX_BACKOFF_STEPS);
            self.backed_off_at = tick;
        }
    }

    /// Calls the packets that acknowledgements of later ones skipped lost
    /// (unless `reorder` allows them to be that late): what they carried,
    /// and wasn't sent again since, goes in the next packet.
    fn detect_losses(&mut self, reorder: bool) {
        let tolerance = if reorder { u64::from(self.reorder) } else { 0 };
        let Self {
            records,
            views,
            newest_acked,
            pace,
            ..
        } = self;
        for record in records.iter_mut() {
            if !record.live || record.acked || record.lost || record.tick + tolerance >= *newest_acked {
                continue;
            }
            record.lost = true;
            pace.lost(record.bytes);
            for entry in &record.entries {
                let Some(view) = views.get_mut(entry.slot as usize) else {
                    continue;
                };
                // Only if this was its newest record, and not acknowledged.
                let newest = view.generation == entry.generation && view.sent == entry.index;
                let waiting = view.state == CREATING
                    || (view.state == LIVE && entry.index.wrapping_sub(view.base_index) as i32 > 0);
                if newest && waiting {
                    // Changed since: the new state goes anyway, as new.
                    view.early |= !view.unsent;
                    view.unsent = true;
                }
            }
            for &(id, generation) in &record.destroys {
                if let Some(view) = views.get_mut(id as usize)
                    && view.state == DESTROYING
                    && view.generation == generation
                    && view.sent_tick == record.tick as u32
                {
                    view.early |= !view.unsent;
                    view.unsent = true;
                }
            }
        }
    }

    /// Ticks a record waits for its acknowledgement before it is sent
    /// again: the smoothed round trip plus four deviations (at least one
    /// tick of slack), between [`MIN_RESEND_TICKS`] and a second.
    fn resend_ticks(&self, hz: f64) -> u32 {
        let most = (MAX_RESEND_SECONDS * hz).ceil().max(f64::from(MIN_RESEND_TICKS)) as u32;
        let ticks = match self.rtt {
            Some((srtt, var)) => (srtt + (4.0 * var).max(1.0)).ceil() as u32,
            None => (FIRST_RESEND_SECONDS * hz).ceil() as u32,
        };
        ticks.clamp(MIN_RESEND_TICKS, most)
    }

    /// Forgets the oldest packets: the acknowledged ones, and those so old
    /// that no acknowledgement will come.
    fn forget_packets(&mut self, tick: u64, hz: f64) {
        let rtt = self.rtt.map_or(0.0, |(srtt, _)| f64::from(srtt));
        let keep = (REMEMBER_SECONDS * hz)
            .max(rtt * 3.0)
            .min(MAX_REMEMBER_SECONDS * hz.max(1.0));
        while let Some(record) = self.records.front() {
            if record.live && !record.acked {
                if tick.saturating_sub(record.tick) as f64 <= keep {
                    break;
                }
                self.stats.packets_lost += 1;
                if self.forgotten.len() >= MAX_FORGOTTEN {
                    self.forgotten.pop_front();
                }
                self.forgotten.push_back((record.seq, record.tick));
            }
            self.spare.extend(self.records.pop_front());
        }
    }

    /// The whole number of the packet a client calls `seq`: the newest one
    /// that ends with these bits.
    fn number_of(&self, seq: u16) -> Option<u64> {
        let newest = self.next_seq.checked_sub(1)?;
        newest.checked_sub(u64::from((newest as u16).wrapping_sub(seq)))
    }

    /// A round trip of `ticks`, measured by an acknowledgement.
    fn sample_rtt(&mut self, ticks: f32) {
        self.rtt = Some(match self.rtt {
            None => (ticks, ticks / 2.0),
            Some((srtt, var)) => (srtt * 0.875 + ticks * 0.125, var * 0.75 + (srtt - ticks).abs() * 0.25),
        });
    }

    /// The resend timeout now (backed off), and the reordering tolerated.
    #[cfg(test)]
    pub(crate) fn resend_state(&self, hz: f64) -> (u32, u32) {
        (self.timeout_ticks(hz), self.reorder)
    }

    /// The smoothed round trip, in ticks.
    #[cfg(test)]
    pub(crate) fn rtt_ticks(&self) -> Option<f32> {
        self.rtt.map(|r| r.0)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    slot: u32,
    forced: bool,
    acc: f32,
}

/// Settings the server sends by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SendSettings {
    /// Bytes per second per client.
    pub(crate) budget: u32,
    pub(crate) hz: f64,
    pub(crate) tick: u64,
    /// The level's number.
    pub(crate) level: u32,
}

/// The server reads only what changed: the replicated components' changes
/// are tracked, and this is where it stopped looking.
struct Tracking {
    /// [`World::id`]: another world (the game replaced it) is read in full.
    world: u64,
    since: Tick,
    /// Each kind's component.
    ids: Vec<ComponentId>,
    replicated: ComponentId,
}

#[derive(Default)]
pub(crate) struct Server {
    pub(crate) slots: Vec<Slot>,
    free: Vec<u32>,
    pub(crate) words: Vec<u32>,
    /// Ids whose words, components or owner changed this tick.
    changed: Vec<u32>,
    /// Ids given out or handed over since the last extraction: read in full.
    fresh: Vec<u32>,
    tracking: Option<Tracking>,
    /// The next id the rolling re-read (`SWEEP_TICKS`) looks at.
    sweep: usize,
    pub(crate) clients: BTreeMap<PeerId, Conn>,
    pub(crate) interest: Option<Interest>,
    pub(crate) rules: ResendRules,
    sync_count: u64,
    /// The first ids are the level's shared things, on every machine: how
    /// many, and what they were when it was loaded.
    shared: usize,
    level_words: Vec<u32>,
    level_present: Vec<u64>,
    // Scratch, reused every tick.
    found: Vec<Entity>,
    candidates: Vec<Candidate>,
    viewers: Vec<InterestViewer>,
    entities: Vec<InterestEntity>,
    writer: BitWriter,
    owned: Vec<(PeerId, Entity)>,
    touched: Vec<Entity>,
    read: Vec<u32>,
}

impl Server {
    /// What the last [`refresh`](Self::refresh) saw for the first time.
    pub(crate) fn found(&self) -> &[Entity] {
        &self.found
    }

    /// Brings the ids up to date with the world: new replicated entities
    /// get ids, gone ones are marked dead, owners and priorities are read.
    /// `characters`: every player's.
    pub(crate) fn refresh(
        &mut self,
        world: &mut World,
        arrived: &mut Vec<Entity>,
        characters: &BTreeMap<PeerId, Entity>,
    ) {
        let marks = |e: Entity, rep: &Replicated| Marks {
            made_for: rep.made_for,
            stays: rep.stays,
            global: rep.global,
            character: rep.made_for.is_some_and(|p| characters.get(&p) == Some(&e)),
        };
        self.sync_count += 1;
        let stamp = self.sync_count;
        self.found.clear();
        {
            let slots = &mut self.slots;
            let found = &mut self.found;
            let fresh = &mut self.fresh;
            world
                .query::<(Entity, &Replicated)>()
                .include_disabled()
                .for_each(|(e, rep)| {
                    match rep.id.and_then(|id| slots.get_mut(id as usize).map(|slot| (id, slot))) {
                        Some((id, slot)) if slot.alive && slot.entity == e => {
                            slot.seen = stamp;
                            if slot.meta.owner != rep.owner {
                                // A handoff: a new authority epoch (as `Authority::handoff`).
                                slot.meta.owner = rep.owner;
                                slot.meta.epoch = slot.meta.epoch.wrapping_add(1);
                                fresh.push(id);
                            }
                            let marks = marks(e, rep);
                            if slot.meta.marks != marks {
                                slot.meta.marks = marks;
                                fresh.push(id);
                            }
                            slot.priority = rep.priority;
                            slot.global = rep.global;
                        }
                        _ => found.push(e),
                    }
                });
        }
        for i in 0..self.found.len() {
            let e = self.found[i];
            let id = match self.free.pop() {
                Some(id) => id,
                None => {
                    self.slots.push(Slot {
                        entity: e,
                        generation: 0,
                        alive: false,
                        seen: 0,
                        present: 0,
                        meta: Meta::default(),
                        priority: 1.0,
                        global: false,
                        position: None,
                        known_by: 0,
                        listed: 0,
                    });
                    (self.slots.len() - 1) as u32
                }
            };
            let Some(rep) = world.get_mut::<Replicated>(e) else {
                continue;
            };
            rep.id = Some(id);
            let (owner, priority, global, prefab) = (rep.owner, rep.priority, rep.global, rep.prefab);
            let marks = marks(e, rep);
            arrived.push(e);
            let slot = &mut self.slots[id as usize];
            slot.entity = e;
            slot.generation = slot.generation.wrapping_add(1);
            slot.alive = true;
            slot.seen = stamp;
            slot.meta = Meta {
                owner,
                epoch: 0,
                prefab,
                marks,
            };
            slot.priority = priority;
            slot.global = global;
            self.fresh.push(id);
        }
        for (id, slot) in self.slots.iter_mut().enumerate() {
            if slot.alive && slot.seen != stamp {
                slot.alive = false;
                slot.position = None;
                if slot.known_by == 0 && id >= self.shared {
                    self.free.push(id as u32);
                }
            }
        }
    }

    /// Forgets every entity, for another level. The clients stay, and get
    /// nothing until they [enter](Self::enter) it.
    pub(crate) fn restart(&mut self, interest: Option<Interest>) {
        let mut clients = std::mem::take(&mut self.clients);
        for conn in clients.values_mut() {
            *conn = Conn {
                ready: conn.ready,
                rejected: conn.rejected,
                told: conn.told,
                hz: conn.hz,
                stats: conn.stats,
                resends: conn.resends,
                rtt: conn.rtt,
                ..Conn::new(conn.link)
            };
        }
        *self = Self {
            clients,
            interest,
            rules: self.rules,
            ..Self::default()
        };
    }

    /// `things`, in this order, are the level's shared entities: they get
    /// the first ids, and what they are now is what every client has too.
    pub(crate) fn begin_level(&mut self, things: &[Entity], kinds: &[Kind], stride: usize, world: &World) {
        self.shared = things.len();
        self.words.resize(things.len() * stride, 0);
        for (id, &entity) in things.iter().enumerate() {
            let words = &mut self.words[id * stride..(id + 1) * stride];
            self.slots.push(Slot {
                entity,
                generation: 1,
                alive: true,
                seen: 0,
                present: super::kinds::read_all(kinds, world, entity, words),
                meta: Meta::default(),
                priority: 1.0,
                global: false,
                position: None,
                known_by: 0,
                listed: 0,
            });
        }
        self.level_words.clone_from(&self.words);
        self.level_present = self.slots.iter().map(|s| s.present).collect();
    }

    /// `peer` has loaded the level: it has the shared things as the file
    /// has them, and hears from now on what is different. Its tick rate, if
    /// it wasn't there already.
    pub(crate) fn enter(&mut self, peer: PeerId, stride: usize) -> Option<f64> {
        let conn = self.clients.get_mut(&peer).filter(|c| c.ready && !c.entered)?;
        conn.entered = true;
        // Number 0 is the file itself.
        conn.next_seq = 1;
        conn.views = self
            .level_present
            .iter()
            .map(|&present| ViewState {
                state: LIVE,
                generation: 1,
                base_present: present,
                dirty: true,
                unsent: true,
                ..ViewState::default()
            })
            .collect();
        for slot in &mut self.slots[..self.shared] {
            slot.known_by += 1;
        }
        debug_assert_eq!(self.level_words.len(), self.shared * stride);
        conn.base_words.clone_from(&self.level_words);
        Some(conn.hz)
    }

    /// Brings the live entities' words and kinds up to date with the world
    /// (after [`refresh`](Self::refresh) and the inputs), and lists the
    /// ids that changed. Only entities whose replicated components changed
    /// are read (the world's change tracking says which), plus the new
    /// ones and a few more each tick (`SWEEP_TICKS`); the first time, or
    /// in a world it hasn't seen, everything is. With interest, positions
    /// are read for every live entity.
    pub(crate) fn extract(
        &mut self,
        world: &mut World,
        kinds: &[Kind],
        stride: usize,
        position: &dyn Fn(&World, Entity) -> Option<Vec3>,
    ) {
        self.words.resize(self.slots.len() * stride, 0);
        self.changed.clear();
        let stamp = self.sync_count;
        let n = self.slots.len();
        match &mut self.tracking {
            Some(t) if t.world == world.id() => {
                self.touched.clear();
                for &id in &t.ids {
                    // Only replicated entities: the archetypes with both.
                    let ids = [id, t.replicated];
                    let query = ChunkQuery::new(&ids)
                        .writes(0)
                        .changed(1)
                        .since(t.since)
                        .include_disabled();
                    let touched = &mut self.touched;
                    world
                        .raw()
                        .query_chunks(query, |chunk| touched.extend_from_slice(chunk.entities));
                    // A component taken off an entity that stays.
                    self.touched
                        .extend_from_slice(world.raw_ref().removed_dynamic(id, t.since));
                }
                t.since = world.advance_change_tick();
                for i in 0..self.touched.len() {
                    let e = self.touched[i];
                    let Some(id) = world.get::<Replicated>(e).and_then(|r| r.id) else {
                        continue;
                    };
                    if self.slots.get(id as usize).is_some_and(|s| s.alive && s.entity == e) {
                        self.read_slot(world, kinds, stride, id, false, stamp);
                    }
                }
                for _ in 0..n.div_ceil(SWEEP_TICKS).min(n) {
                    let id = (self.sweep % n) as u32;
                    self.sweep = self.sweep.wrapping_add(1);
                    self.read_slot(world, kinds, stride, id, false, stamp);
                }
            }
            _ => {
                let ids = kinds.iter().map(|k| k.access.track(world)).collect();
                let replicated = world.register::<Replicated>();
                self.tracking = Some(Tracking {
                    world: world.id(),
                    since: world.advance_change_tick(),
                    ids,
                    replicated,
                });
                for id in 0..n as u32 {
                    self.read_slot(world, kinds, stride, id, false, stamp);
                }
            }
        }
        for i in 0..self.fresh.len() {
            let id = self.fresh[i];
            self.read_slot(world, kinds, stride, id, true, stamp);
        }
        self.fresh.clear();
        if self.interest.is_some() {
            for slot in self.slots.iter_mut().filter(|s| s.alive) {
                slot.position = position(world, slot.entity);
            }
        }
    }

    /// Notes what each client's player may not know of ([`Replication::seen_by`]).
    ///
    /// [`Replication::seen_by`]: super::Replication::seen_by
    pub(crate) fn look(&mut self, world: &World, seen: Option<&super::SeenFn>) {
        let Some(seen) = seen else { return };
        for (&peer, conn) in self.clients.iter_mut().filter(|(_, c)| c.entered) {
            conn.unseen.clear();
            conn.unseen.extend(self.slots.iter().enumerate().map(|(id, slot)| {
                // What came with the level's file is there already.
                id >= self.shared && slot.alive && slot.meta.owner != Some(peer) && !seen(world, peer, slot.entity)
            }));
        }
    }

    /// Reads one live entity's words and kinds; lists it in `changed` if
    /// they differ from what it had (or `force`).
    fn read_slot(&mut self, world: &World, kinds: &[Kind], stride: usize, id: u32, force: bool, stamp: u64) {
        let Some(slot) = self.slots.get_mut(id as usize).filter(|s| s.alive) else {
            return;
        };
        self.read.resize(stride, 0);
        let present = super::kinds::read_all(kinds, world, slot.entity, &mut self.read);
        let words = &mut self.words[id as usize * stride..(id as usize + 1) * stride];
        if force || present != slot.present || *words != self.read[..] {
            words.copy_from_slice(&self.read);
            slot.present = present;
            if slot.listed != stamp {
                slot.listed = stamp;
                self.changed.push(id);
            }
        }
    }

    /// No client is ready, so nothing is extracted: forget where reading
    /// stopped (the first client's tick reads everything) and what was
    /// waiting to be read in full, so nothing piles up meanwhile.
    pub(crate) fn idle(&mut self) {
        self.fresh.clear();
        self.tracking = None;
    }

    /// How the server resends to `peer`, at `hz` ticks a second.
    pub(crate) fn resend_stats(&self, peer: PeerId, hz: f64) -> Option<ResendStats> {
        let conn = self.clients.get(&peer)?;
        let (timeout_ticks, backoff) = if self.rules.backoff {
            (conn.timeout_ticks(hz), conn.backoff)
        } else {
            (conn.resend_ticks(hz), 0)
        };
        Some(ResendStats {
            timeout_ticks,
            backoff,
            reorder_ticks: if self.rules.reorder { conn.reorder } else { 0 },
            ..conn.resends
        })
    }

    /// Ids waiting to be read in full.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.fresh.len()
    }

    /// The ids listed as changed by the last extraction.
    #[cfg(test)]
    pub(crate) fn changed(&self) -> &[u32] {
        &self.changed
    }

    /// The tick up to which the world's changes have been read, for
    /// keeping the logs of removed components until then.
    pub(crate) fn changes_seen(&self, world: &World) -> Option<Tick> {
        self.tracking
            .as_ref()
            .filter(|t| t.world == world.id())
            .map(|t| t.since)
    }

    /// The live entity with net id `id`.
    pub(crate) fn entity(&self, id: u32) -> Option<Entity> {
        self.slots.get(id as usize).filter(|s| s.alive).map(|s| s.entity)
    }

    /// Entities owned by each client (and the host), for applying inputs.
    pub(crate) fn owned(&mut self) -> &[(PeerId, Entity)] {
        self.owned.clear();
        self.owned.extend(
            self.slots
                .iter()
                .filter(|s| s.alive)
                .filter_map(|s| s.meta.owner.map(|o| (o, s.entity))),
        );
        &self.owned
    }

    /// A client that connected.
    pub(crate) fn add_client(&mut self, peer: PeerId, link: u64) {
        self.clients.entry(peer).or_insert_with(|| Conn::new(link));
    }

    /// A client that left: what it knew is forgotten, and ids only it still
    /// knew can be reused.
    pub(crate) fn remove_client(&mut self, peer: PeerId) {
        let Some(conn) = self.clients.remove(&peer) else { return };
        for (id, view) in conn.views.iter().enumerate() {
            if view.state == NONE {
                continue;
            }
            let slot = &mut self.slots[id];
            if view.generation == slot.generation {
                slot.known_by = slot.known_by.saturating_sub(1);
                if !slot.alive && slot.known_by == 0 && id >= self.shared {
                    self.free.push(id as u32);
                }
            }
        }
        if let Some(interest) = &mut self.interest {
            interest.remove_peer(peer);
        }
    }

    /// A `CLIENT` packet: acknowledgements, then inputs.
    pub(crate) fn receive(
        &mut self,
        peer: PeerId,
        bytes: &[u8],
        stride: usize,
        tick: u64,
        level: u32,
        inputs: Option<&mut (dyn InputStream + 'static)>,
    ) -> Option<()> {
        let mut r = BitReader::new(bytes);
        if r.read(wire::KIND_BITS)? != wire::CLIENT {
            return None;
        }
        if r.read(wire::LEVEL_BITS)? != level & 15 {
            return None; // sent before the level changed
        }
        let shared = self.shared;
        let conn = self.clients.get_mut(&peer).filter(|c| c.entered)?;
        if r.read_bool()? {
            let latest = r.read(16)? as u16;
            let words = r.read(wire::ACK_WORDS_BITS)? as u16 + 1;
            let mut acknowledged = |back: u16| {
                let seq = latest.wrapping_sub(back);
                acknowledge(conn, (&mut self.slots, &mut self.free, shared), seq, stride, tick);
            };
            acknowledged(0);
            for word in 0..words {
                let mut mask = u64::from(r.read(32)?) | u64::from(r.read(32)?) << 32;
                while mask != 0 {
                    acknowledged(word * 64 + mask.trailing_zeros() as u16 + 1);
                    mask &= mask - 1;
                }
            }
        }
        let count = r.read_varint()? as usize;
        if count > 0 {
            let first = r.read(16)? as u16;
            inputs?.receive(peer, first, count, &mut r)?;
        }
        Some(())
    }

    /// Sends every ready client its packets for this tick.
    pub(crate) fn send(
        &mut self,
        endpoint: &mut NetMessages,
        kinds: &[Kind],
        stride: usize,
        settings: SendSettings,
        inputs: Option<&(dyn InputStream + 'static)>,
    ) {
        self.update_interest(settings.tick);
        let peers: Vec<PeerId> = self.clients.keys().copied().collect();
        for peer in peers {
            let input_ack = inputs.and_then(|i| i.ack(peer));
            let applied = inputs.filter(|i| i.asks_level()).map(|i| i.applied_at(peer));
            self.send_to(peer, endpoint, kinds, stride, settings, (input_ack, applied));
        }
    }

    fn update_interest(&mut self, tick: u64) {
        let Some(interest) = &mut self.interest else { return };
        self.viewers.clear();
        self.entities.clear();
        let now = self.sync_count;
        for conn in self.clients.values_mut() {
            if let Some(position) = conn.viewer {
                conn.look_from(position, now);
            }
        }
        for (id, slot) in self.slots.iter().enumerate() {
            if !slot.alive {
                continue;
            }
            let Some(position) = slot.position else { continue };
            if let Some(owner) = slot.meta.owner
                && let Some(conn) = self.clients.get_mut(&owner).filter(|c| c.viewer.is_none())
            {
                conn.look_from(position, now);
            }
            if !slot.global {
                self.entities.push(InterestEntity {
                    id: id as u64,
                    position,
                });
            }
        }
        for (&peer, conn) in self.clients.iter().filter(|(_, c)| c.entered) {
            let from = conn.seen_from.iter();
            self.viewers
                .extend(from.map(|&position| InterestViewer { peer, position }));
        }
        interest.update(tick, &self.viewers, &self.entities);
    }

    fn send_to(
        &mut self,
        peer: PeerId,
        endpoint: &mut NetMessages,
        kinds: &[Kind],
        stride: usize,
        settings: SendSettings,
        (input_ack, applied): (Option<u16>, Option<u32>),
    ) {
        let Self {
            slots,
            words,
            changed,
            clients,
            interest,
            candidates,
            writer,
            rules,
            shared,
            ..
        } = self;
        let Some(conn) = clients.get_mut(&peer) else { return };
        if !conn.entered {
            return;
        }
        if conn.views.len() < slots.len() {
            conn.views.resize(slots.len(), ViewState::default());
            conn.base_words.resize(slots.len() * stride, 0);
        }
        for &id in changed.iter() {
            let view = &mut conn.views[id as usize];
            view.dirty = true;
            view.unsent = true;
            view.early = false;
        }
        // Packets the acknowledgements skipped are lost: their records go
        // again now.
        if rules.early {
            conn.detect_losses(rules.reorder);
        }
        // A record not acknowledged within this many ticks goes again.
        let this_tick = settings.tick as u32;
        let resend = if rules.backoff {
            conn.timeout_ticks(settings.hz)
        } else {
            conn.resend_ticks(settings.hz)
        };
        // Whether a record went again because its timeout passed.
        let mut timed_out = false;
        let waited = |view: &ViewState| view.unsent || this_tick.wrapping_sub(view.sent_tick) >= resend;

        // Interest: which ring each entity is in for this client, this tick.
        let tiers = interest.as_ref().map(|i| {
            i.config()
                .tiers
                .iter()
                .map(|t| 1.0 / t.every.max(1) as f32)
                .collect::<Vec<_>>()
        });
        for view in &mut conn.views {
            view.scope = 0;
            view.due = false;
        }
        match interest {
            Some(interest) => {
                for e in interest.entries(peer) {
                    let view = &mut conn.views[e.entity as usize];
                    view.scope = e.tier + 1;
                    view.due = e.send;
                }
                for (id, slot) in slots.iter().enumerate() {
                    if slot.alive && (slot.global || slot.position.is_none() || slot.meta.owner == Some(peer)) {
                        conn.views[id].scope = 1;
                        conn.views[id].due = true;
                    }
                }
                // The level's own things don't leave a client: far ones are
                // heard of once a second.
                let far = tiers.as_ref().map_or(1, |t| t.len().max(1) as u8);
                let second = settings.hz.max(1.0) as u64;
                for (id, view) in conn.views[..*shared].iter_mut().enumerate() {
                    if view.scope == 0 {
                        view.scope = far;
                        view.due = (settings.tick + id as u64).is_multiple_of(second);
                    }
                }
            }
            None => {
                for (id, slot) in slots.iter().enumerate() {
                    if slot.alive {
                        conn.views[id].scope = 1;
                        conn.views[id].due = true;
                    }
                }
            }
        }

        for (view, _) in conn.views.iter_mut().zip(&conn.unseen).filter(|(_, unseen)| **unseen) {
            view.scope = 0;
            view.due = false;
        }

        // Start, keep and stop telling the client about entities.
        candidates.clear();
        let mut destroying = 0usize;
        for (id, slot) in slots.iter_mut().enumerate() {
            let view = &mut conn.views[id];
            let wanted = slot.alive && view.scope > 0;
            if view.state != NONE && view.generation != slot.generation && view.state != DESTROYING {
                // Defensive: an id reused under a view that wasn't cleared.
                view.state = DESTROYING;
                view.unsent = true;
            }
            match (view.state, wanted) {
                (NONE, true) => {
                    *view = ViewState {
                        state: CREATING,
                        generation: slot.generation,
                        scope: view.scope,
                        due: view.due,
                        unsent: true,
                        ..ViewState::default()
                    };
                    slot.known_by += 1;
                }
                (CREATING | LIVE, false) => {
                    view.state = DESTROYING;
                    view.unsent = true;
                }
                _ => {}
            }
            match view.state {
                CREATING => {
                    // A spawn goes again only when it changed or its
                    // acknowledgement is overdue (an owned one: always).
                    let owned = slot.meta.owner == Some(peer);
                    if owned || waited(view) {
                        view.acc += slot.priority.max(0.0) * 2.0 + 1.0;
                        candidates.push(Candidate {
                            slot: id as u32,
                            forced: owned,
                            acc: view.acc,
                        });
                    }
                }
                LIVE => {
                    // Only entities that changed (or whose baseline did) are
                    // compared; the rest are known to match their baseline.
                    let changed = view.dirty && {
                        let base = &conn.base_words[id * stride..(id + 1) * stride];
                        let now = &words[id * stride..(id + 1) * stride];
                        view.base_present != slot.present
                            || view.base_meta != slot.meta
                            || changed_words(kinds, slot.present, base, now)
                    };
                    view.dirty = changed;
                    // Nothing to tell: nothing waits to go either.
                    view.unsent &= changed;
                    view.early &= view.unsent;
                    let owned = slot.meta.owner == Some(peer);
                    // A change goes once; until the client acknowledges
                    // it, again only after the resend timeout.
                    if (changed && waited(view)) || owned {
                        let weight = tiers
                            .as_ref()
                            .and_then(|t| t.get(usize::from(view.scope.max(1) - 1)).copied())
                            .unwrap_or(1.0);
                        view.acc += slot.priority.max(0.0) * weight;
                        if owned || view.due {
                            candidates.push(Candidate {
                                slot: id as u32,
                                forced: owned,
                                acc: view.acc,
                            });
                        }
                    }
                }
                DESTROYING if waited(view) => destroying += 1,
                _ => {}
            }
        }
        candidates.sort_by(|a, b| b.forced.cmp(&a.forced).then(b.acc.total_cmp(&a.acc)));

        conn.forget_packets(settings.tick, settings.hz);
        // The budget, or what the connection carries: a token bucket
        // refilled every tick, allowed to save up a few ticks' worth for
        // bursts (spawning many at once).
        let hz = settings.hz.max(1.0);
        let budget = f64::from(settings.budget);
        let round_trip = conn.rtt.map_or(0.0, |(srtt, _)| srtt);
        let overdue = conn
            .records
            .front()
            .is_some_and(|r| r.live && !r.acked && settings.tick - r.tick > u64::from(conn.timeout_ticks(hz)));
        let rate = conn.pace.update(settings.tick, hz, budget, round_trip, overdue);
        conn.stats.rate = rate as u32;
        let per_tick = rate / hz;
        conn.tokens = (conn.tokens + per_tick).min(per_tick * 4.0 + MAX_PACKET as f64);
        // Its own things always go, but not into a queue: on a connection
        // that carries less than the budget they wait for their turn, a
        // fifth of a second at most.
        conn.tokens = conn.tokens.max(-rate / 5.0);
        let too_soon = rate < budget && conn.tokens < 0.0;
        // What waits in front of the connection already is older than what
        // would go now.
        if too_soon || !endpoint.has_room(peer) {
            conn.pace.held_back();
            conn.stats.deferred += candidates.len() as u64;
            return;
        }
        let mut next = 0usize;
        while conn.records.len() < MAX_REMEMBERED {
            let number = conn.next_seq;
            let seq = number as u16;
            conn.next_seq += 1;
            let mut record = conn.spare.pop().unwrap_or_default();
            record.seq = number;
            record.tick = settings.tick;
            record.live = true;
            record.acked = false;
            record.lost = false;
            record.entries.clear();
            record.words.clear();
            record.destroys.clear();

            writer.clear();
            writer.write(wire::STATE, wire::KIND_BITS);
            writer.write(settings.level & 15, wire::LEVEL_BITS);
            writer.write(u32::from(seq), 16);
            writer.write_varint(settings.tick);
            writer.write_bool(input_ack.is_some());
            if let Some(ack) = input_ack {
                writer.write(u32::from(ack), 16);
            }
            if let Some(tick) = applied {
                writer.write(tick, 32);
            }
            // Destroys go once, then again after the resend timeout until
            // a packet carrying them is acknowledged.
            let n_destroy = destroying.min(MAX_DESTROYS);
            writer.write_varint(n_destroy as u64);
            for (id, view) in conn.views.iter_mut().enumerate() {
                if record.destroys.len() == n_destroy {
                    break;
                }
                if view.state == DESTROYING && waited(view) {
                    timed_out |= !view.unsent;
                    count_resend(&mut conn.resends, view);
                    writer.write_varint(id as u64);
                    record.destroys.push((id as u32, view.generation));
                    view.unsent = false;
                    view.sent_tick = this_tick;
                }
            }
            destroying -= n_destroy;
            conn.stats.destroys_sent += n_destroy as u64;
            // Each record is preceded by a 1 bit; a 0 bit ends the packet.
            let mut records = 0u64;
            while next < candidates.len() {
                let c = candidates[next];
                let id = c.slot as usize;
                let slot = &slots[id];
                let view = &mut conn.views[id];
                let now = &words[id * stride..(id + 1) * stride];
                let current = View {
                    present: slot.present,
                    meta: slot.meta,
                    words: now,
                };
                let create = view.state == CREATING;
                // Name the baseline only while the client surely still has
                // it: among the newest HISTORY records it was sent, and
                // near enough for the 16 bits a distance has (a door nobody
                // touched for twenty minutes goes in full).
                let base = (view.state == LIVE
                    && view.sent.wrapping_sub(view.base_index) < HISTORY as u32
                    && number - view.base_seq <= u64::from(u16::MAX))
                .then(|| {
                    (
                        (number - view.base_seq) as u16,
                        View {
                            present: view.base_present,
                            meta: view.base_meta,
                            words: &conn.base_words[id * stride..(id + 1) * stride],
                        },
                    )
                });
                let mark = writer.bit_len();
                writer.write_bool(true);
                wire::write_record(writer, kinds, c.slot, create, current, base);
                let bytes = writer.byte_len() + 1;
                let over_packet = bytes > MAX_PACKET && records > 0;
                let over_budget = !c.forced && bytes as f64 > conn.tokens;
                if over_packet || over_budget {
                    writer.truncate(mark);
                    break;
                }
                view.sent = view.sent.wrapping_add(1);
                view.acc = 0.0;
                timed_out |= !c.forced && !view.unsent;
                if !c.forced {
                    count_resend(&mut conn.resends, view);
                }
                view.early = false;
                view.unsent = false;
                view.sent_tick = this_tick;
                record.entries.push(Entry {
                    slot: c.slot,
                    generation: view.generation,
                    index: view.sent,
                    present: slot.present,
                    meta: slot.meta,
                    at: record.words.len() as u32,
                });
                record.words.extend_from_slice(now);
                records += 1;
                match (create, base.is_some()) {
                    (true, _) => conn.stats.creates_sent += 1,
                    (false, true) => conn.stats.deltas_sent += 1,
                    (false, false) => conn.stats.fulls_sent += 1,
                }
                next += 1;
            }
            writer.write_bool(false);
            let bytes = writer.finish();
            let sent = bytes.len();
            record.bytes = sent;
            if endpoint.send_internal(peer, false, bytes.to_vec()).is_err() {
                record_unsent(&mut record, &mut conn.views);
                conn.records.push_back(record);
                break;
            }
            conn.records.push_back(record);
            conn.stats.packets_sent += 1;
            conn.stats.bytes_sent += sent as u64;
            conn.stats.records_sent += records;
            conn.tokens -= sent as f64;
            let more = next < candidates.len();
            if !more || records == 0 || (conn.tokens <= 0.0 && !candidates[next].forced) {
                break;
            }
        }
        if next < candidates.len() {
            conn.pace.held_back();
        }
        conn.stats.deferred += (candidates.len() - next) as u64;
        if timed_out && rules.backoff {
            conn.back_off(this_tick, resend);
        }
    }
}

/// Counts a record about to go (not an owned one, which goes every tick):
/// a resend if nothing changed since it last went.
fn count_resend(resends: &mut ResendStats, view: &mut ViewState) {
    if view.early {
        resends.early_resends += 1;
    } else if !view.unsent {
        resends.timeout_resends += 1;
    }
    view.early = false;
}

/// A packet the transport refused: nothing in it can be acknowledged,
/// and what it carried waits to go out (it never did).
fn record_unsent(record: &mut PacketRecord, views: &mut [ViewState]) {
    record.live = false;
    for entry in &record.entries {
        if let Some(view) = views.get_mut(entry.slot as usize) {
            view.unsent = true;
        }
    }
    for &(id, _) in &record.destroys {
        if let Some(view) = views.get_mut(id as usize) {
            view.unsent = true;
        }
    }
}

/// Whether any present kind's words differ.
fn changed_words(kinds: &[Kind], present: u64, base: &[u32], now: &[u32]) -> bool {
    kinds.iter().enumerate().any(|(i, k)| {
        present & (1 << i) != 0 && base[k.offset..k.offset + k.words()] != now[k.offset..k.offset + k.words()]
    })
}

/// The client has packet `seq`: what it carried becomes the baselines.
fn acknowledge(
    conn: &mut Conn,
    (slots, free, shared): (&mut [Slot], &mut Vec<u32>, usize),
    seq: u16,
    stride: usize,
    tick: u64,
) {
    let Some(number) = conn.number_of(seq) else { return };
    let first = conn.records.front().map_or(conn.next_seq, |r| r.seq);
    let Some(at) = number.checked_sub(first).map(|at| at as usize) else {
        if let Some(i) = conn.forgotten.iter().position(|f| f.0 == number) {
            // Too late to be of use, but one after the other they say how
            // long the way is, and so how long to remember packets. A single
            // one only says that nothing came through for a while.
            if let Some((_, sent)) = conn.forgotten.remove(i) {
                conn.stats.acks_too_late += 1;
                let last = conn.late_ack.replace(tick);
                if last.is_some_and(|last| last < tick && tick - last <= LATE_ACKS_APART) {
                    conn.sample_rtt(tick.saturating_sub(sent) as f32);
                }
            }
        }
        return;
    };
    let Some(record) = conn.records.get(at).filter(|r| r.live && !r.acked) else {
        return;
    };
    let (number, sent, lost) = (record.seq, record.tick, record.lost);
    conn.pace.acked(record.bytes, tick.saturating_sub(sent));
    conn.sample_rtt(tick.saturating_sub(sent) as f32);
    // The client is reachable: resends wait the plain timeout again.
    conn.backoff = 0;
    if lost {
        // Called lost, resent, and it arrived after all: the link reorders
        // packets this far. Wait that long before calling the next lost.
        let late = conn.newest_acked.saturating_sub(sent).min(u64::from(u32::MAX)) as u32;
        conn.resends.late_acks += 1;
        conn.reorder = conn.reorder.max((conn.reorder + 1).min(late));
        conn.reorder_quiet = 0;
    } else {
        conn.reorder_quiet += 1;
        if conn.reorder_quiet >= REORDER_DECAY {
            conn.reorder = conn.reorder.saturating_sub(1);
            conn.reorder_quiet = 0;
        }
    }
    conn.newest_acked = conn.newest_acked.max(sent);
    let Conn {
        records,
        views,
        base_words,
        stats,
        ..
    } = conn;
    let Some(record) = records.get_mut(at) else { return };
    record.acked = true;
    stats.packets_acked += 1;

    for entry in &record.entries {
        let Some(view) = views.get_mut(entry.slot as usize) else {
            continue;
        };
        if view.generation != entry.generation || !(view.state == CREATING || view.state == LIVE) {
            continue;
        }
        if view.state == LIVE && entry.index.wrapping_sub(view.base_index) as i32 <= 0 {
            continue; // an older record than the baseline
        }
        view.state = LIVE;
        view.dirty = true; // a new baseline: compare it with the entity
        view.base_seq = number;
        view.base_present = entry.present;
        view.base_meta = entry.meta;
        view.base_index = entry.index;
        let at = entry.at as usize;
        let id = entry.slot as usize;
        base_words[id * stride..(id + 1) * stride].copy_from_slice(&record.words[at..at + stride]);
    }
    for &(id, generation) in &record.destroys {
        let Some(view) = views.get_mut(id as usize) else {
            continue;
        };
        if view.state != DESTROYING || view.generation != generation {
            continue;
        }
        view.state = NONE;
        let slot = &mut slots[id as usize];
        if slot.generation == generation {
            slot.known_by = slot.known_by.saturating_sub(1);
            if !slot.alive && slot.known_by == 0 && id as usize >= shared {
                free.push(id);
            }
        }
    }
}
