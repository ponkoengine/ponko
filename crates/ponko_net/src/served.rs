//! Server-ordered lockstep ([`Lockstep::serve`]): one peer, the server, decides
//! what goes into every tick and never waits for anyone.
//!
//! Every peer still runs the same deterministic simulation from the same
//! inputs, as in the classic session ([`Lockstep::host`]). What changes is who
//! decides a tick's inputs:
//!
//! - **The server** runs on its own clock (the game's `fixed_hz`). For each
//!   tick it packs the inputs that have arrived and are due, and sends that
//!   one package to every client. An input that arrives after the tick it
//!   asked for goes into the next tick the server builds: late inputs are
//!   moved, never dropped and never waited for. Fragmented inputs are
//!   eligible only after reassembly. A tick holds at most one input per
//!   player. Players take turns going first when filling the tick's budget.
//! - **Clients** run a tick only once its package arrived, exactly as the
//!   server ran it. A client that falls behind runs several ticks per frame
//!   ([`Lockstep::backlog`]) until it caught up; one that stays further behind
//!   than [`ServeOptions::max_behind`] is dropped and may rejoin.
//! - **Input delay** is the server's choice per client, from the round trip
//!   it measures, renegotiated every [`ServeOptions::renegotiate_every`]
//!   ticks: a client asks for its input to run at the newest tick it has
//!   plus that delay, which is about when the input reaches the server.
//!
//! Joining is the classic session's ("Joining a running session" in the
//! guide): the same `HELLO`, the same capture of the world, the same chunks
//! (with the roster of present players added) and the same rejoin tokens.
//! A server-ordered session always runs: every client joins a running one,
//! and is present from the tick after the capture. Clients that ask about
//! the same time share one capture: a capture serves every joiner (and
//! every resync) that comes while it is encoded or within [`SHARE_FOR`] of
//! its tick, while the server keeps its ticks from the captured one on
//! (in buffers set aside when it captures).
//! Transfers are paced per client: a window of chunks in flight that grows
//! while they arrive and halves when they go missing, spread over the
//! client's round trip.
//!
//! Every [`Lockstep::checksum_every`] ticks the server and its clients compare
//! checks ([`super::desync`]): the server is the reference. When a
//! client's differs, the server reports it, stops comparing with that client
//! and, if [`Lockstep::resyncs`] allows, makes it take the server's state again
//! (`RESYNC`): the client goes back to the capture's tick, downloads the
//! state like a joiner, loads it, checks it and runs the ticks since from
//! the server's packages, which the server sends it again. Its slot and
//! inputs go on meanwhile; nobody waits. After the last resync allowed, the
//! next desync drops it.
//!
//! # Packets
//!
//! The classic header (magic, version, kind), then:
//!
//! | Kind | Way | Body |
//! |---|---|---|
//! | `WELCOME` (12) | server → client | the client's nonce `u64`, player `u16`, players `u16`, the server's player `u16` (players for a dedicated one), input delay `u32`, checksum interval `u32`, rejoin token `u64`, input limit `u32`, connection `u32` |
//! | `TICKS` (13) | server → client | next input number expected `u32`, input delay `u8`, time stamp `u32` (0: none), first tick `u64`, tick count `u8`, then per tick its length `u16` and its body |
//! | `ORDERS` (14) | client → server | first tick missing `u64`, next tick to run `u64`, flags `u8` (1 loaded, 2 caught up), the resyncs the client started `u32` (the server ignores the first three from before its last), echoed stamp `u32`, first input number `u32`, input count `u8`, then per input the tick it asks for `u64`, length `u16`, bytes |
//! | `STATE` (15) | server → client | capture `u32`, tick `u64`, total length `u64`, chunk index `u32`, roster (a bit per slot, 32 bytes), chunk |
//! | `RESYNC` (16) | server → client | resync number `u32`, capture `u32`, tick `u64`, then the server's check that differed; resent until the client's `ORDERS` count the resync |
//! | `ORDER_PART` (17) | client → server | connection `u32`, input number `u64`, requested tick `u64`, total bytes `u32`, chunk index `u32`, bytes |
//! | `TICK_PART` (18) | server → client | connection `u32`, tick `u64`, resync number `u64`, total bytes `u32`, chunk index `u32`, bytes |
//! | `PART_ACK` (19) | both | connection `u32`, input number or tick `u64`, zero or the tick's resync number `u64`, first missing chunk `u32`, received bitmap (32 bytes) |
//!
//! A tick's body is a list of entries: player `u16`, length `u16`, bytes;
//! length `0xFFFF` means the player joined in this tick, `0xFFFE` that they
//! left, `0xFFFD` introduces a `u32` input length, and `0xFFFC` (of player 0)
//! that every peer [starts over](Lockstep::starts_over) after the tick. An input or a tick
//! body larger than its packet goes in `ORDER_PART` or `TICK_PART` chunks,
//! acknowledged with `PART_ACK` like state chunks, one at a time in each
//! direction; `ORDERS` and `TICKS` skip it, and their cumulative
//! acknowledgements pass it once all of it arrived. The server builds a
//! tick larger than a packet only once every client has the last one.
//! Clients acknowledge state chunks with the classic `SNAP_ACK`, and
//! both sides use the classic `HELLO`, `CHALLENGE`, `CHECK`, `REJECT` and
//! `BYE` ([`gate`]).

use std::collections::VecDeque;
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use ponko_ecs::World;
use serde::de::DeserializeOwned;

use super::desync::{Check, DesyncLog, StateHash, StateSections};
use super::lockstep::{
    BYE, CHECK, CHUNK_RESEND, FLUSH_PACKETS, HELLO, JoinProgress, Local, Lockstep, LockstepState, LockstepStats, MAGIC,
    MAX_DELAY, MAX_INPUT_BYTES, PACKET, PlayerChange, REJECT, RESEND, Reader, Role, SNAP_ACK, Session, Transport, Udp,
    VERSION, WINDOW, random_secret,
};
use super::{LinkQuality, desync, gate, join};
use ponko_base::clock::Instant;
use ponko_base::error::{Error, ErrorKind};

/// The most players a server-ordered session ([`Lockstep::serve`]) takes.
pub const MAX_SERVED_PLAYERS: usize = 256;
/// The hard per-player input limit in a server-ordered session ([`Lockstep::serve`]).
pub const MAX_SERVED_INPUT_BYTES: usize = 128 * 1024;

pub(super) const WELCOME: u8 = 12;
const TICKS: u8 = 13;
const ORDERS: u8 = 14;
const STATE: u8 = 15;
const RESYNC: u8 = 16;
const ORDER_PART: u8 = 17;
const TICK_PART: u8 = 18;
const PART_ACK: u8 = 19;
const PART_CHUNK: usize = PACKET - (6 + 4 + 8 + 8 + 4 + 4);
const PART_WINDOW: usize = 64;
/// Large bodies may fill this much history on the server or backlog on a
/// client. The packet-sized history keeps its existing tick-count limit.
const LARGE_HISTORY: usize = 16 * 1024 * 1024;

const ROSTER_BYTES: usize = MAX_SERVED_PLAYERS / 8;
/// A `STATE` packet's header.
const STATE_HEADER: usize = 4 + 1 + 1 + 4 + 8 + 8 + 4 + ROSTER_BYTES;
/// Bytes of state per `STATE` packet.
const STATE_CHUNK: usize = PACKET - STATE_HEADER;
/// A `TICKS` packet with no tick in it.
const TICKS_HEADER: usize = 4 + 1 + 1 + 4 + 1 + 4 + 8 + 1;
/// A tick body that fits in one packet.
const TICK_BUDGET: usize = PACKET - TICKS_HEADER - 2;
/// An `ORDERS` packet with no input in it.
const ORDERS_HEADER: usize = 4 + 1 + 1 + 8 + 8 + 1 + 4 + 4 + 4 + 1;
const ORDER_HEADER: usize = 8 + 2;
/// One entry of a tick's body, before its bytes.
const ENTRY: usize = 4;
const JOINED: u16 = u16::MAX;
const LEFT: u16 = u16::MAX - 1;
const LARGE: u16 = u16::MAX - 2;
const START_OVER: u16 = u16::MAX - 3;
// Ordinary inputs and roster changes fit their respective packet formats.
const _: () = assert!(ENTRY + MAX_INPUT_BYTES <= TICK_BUDGET);
const _: () = assert!(ENTRY * MAX_SERVED_PLAYERS <= TICK_BUDGET);
const _: () = assert!(ORDERS_HEADER + ORDER_HEADER + MAX_INPUT_BYTES <= PACKET);
/// Ticks the server keeps for its slowest client at most, and a client
/// takes ahead of the one it runs.
const MAX_KEPT: u64 = 1 << 15;
/// Inputs the server queues per client at most; the client resends the rest.
const MAX_QUEUED: usize = 256;
/// The server sends a client something this often at least (its
/// acknowledgements, the input delay, a time stamp).
const KEEPALIVE: Duration = Duration::from_millis(50);
const MIN_RTO: Duration = Duration::from_millis(30);
const MAX_RTO: Duration = Duration::from_secs(1);
/// A capture serves joiners and resyncs that come while it is encoded or
/// within this long of its tick.
pub(super) const SHARE_FOR: Duration = Duration::from_secs(2);
/// State chunks a transfer starts with in flight, and at least keeps.
const FIRST_WINDOW: f64 = 16.0;
const LEAST_WINDOW: f64 = 4.0;
/// State chunks one flush sends to all clients together at most, so that
/// many transfers at once don't hold up the server's ticks.
const CHUNKS_PER_FLUSH: usize = 512;
/// Buffers each pool starts with, and the room each new one gets, so that
/// a warm session doesn't allocate: tick bodies get a whole tick's room,
/// inputs room for a small command.
const POOL: usize = 32;
const INPUT_ROOM: usize = 64;
/// Queued inputs each client starts with room for.
const QUEUE_ROOM: usize = 16;
/// A client's inputs in flight: as many as the longest input delay, and as
/// many again for the round trip.
const PENDING_ROOM: usize = 2 * MAX_DELAY as usize;

fn tick_buffers() -> Vec<Vec<u8>> {
    (0..POOL).map(|_| Vec::with_capacity(TICK_BUDGET)).collect()
}

fn input_buffers(n: usize) -> Vec<Vec<u8>> {
    (0..n).map(|_| Vec::with_capacity(INPUT_ROOM)).collect()
}

fn recycle(spare: &mut Vec<Vec<u8>>, buf: Vec<u8>, limit: usize) {
    if buf.capacity() <= limit {
        spare.push(buf);
    }
}

/// One full-sized chunk, except for the exact remainder at the end.
fn part(total: usize, index: u32) -> Option<std::ops::Range<usize>> {
    let start = (index as usize).checked_mul(PART_CHUNK)?;
    (start < total).then(|| start..(start + PART_CHUNK).min(total))
}

struct Parts {
    /// The order's requested tick, or the tick's number.
    tag: u64,
    data: join::Download,
}

impl Parts {
    fn put(slot: &mut Option<Self>, tag: u64, total: usize, index: u32, bytes: &[u8]) -> bool {
        if part(total, index).is_none_or(|range| range.len() != bytes.len()) {
            return false;
        }
        if slot.is_none() {
            let Some(data) = join::Download::new(0, 0, total as u64, PART_CHUNK) else {
                return false;
            };
            *slot = Some(Self { tag, data });
        }
        slot.as_mut()
            .is_some_and(|p| p.tag == tag && p.data.total() == total && p.data.put(index, bytes, PART_CHUNK))
    }

    fn finish(slot: &mut Option<Self>) -> Option<(u64, Vec<u8>)> {
        if slot.as_ref().is_some_and(|p| p.data.done()) {
            slot.take().map(|p| (p.tag, p.data.into_bytes()))
        } else {
            None
        }
    }
}

fn write_part_id(out: &mut Vec<u8>, connection: u32, id: u64, tag: u64) {
    out.extend_from_slice(&connection.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&tag.to_le_bytes());
}

fn write_part_ack(out: &mut Vec<u8>, connection: u32, id: u64, tag: u64, data: &join::Download) {
    write_part_id(out, connection, id, tag);
    out.extend_from_slice(&data.base.to_le_bytes());
    for i in 0..WINDOW / 8 {
        let mut byte = 0;
        for k in 0..8 {
            byte |= u8::from(data.has(i * 8 + k)) << k;
        }
        out.push(byte);
    }
}

fn part_sender(id: u64, len: usize) -> Box<join::Transfer> {
    let mut sender = Box::new(join::Transfer::new(0, id));
    sender.set_len(len, PART_CHUNK);
    sender
}

/// Room for one more input of `len` bytes in a queue of `count` inputs, of
/// which `large` bytes are in inputs over [`MAX_INPUT_BYTES`]. Large inputs
/// may queue up to twice the limit: one on its way and the next.
fn queue_room(count: usize, large: usize, len: usize, limit: usize) -> bool {
    count < MAX_QUEUED && (len <= MAX_INPUT_BYTES || large + len <= 2 * limit)
}

fn large_bytes<'a>(inputs: impl Iterator<Item = &'a [u8]>) -> usize {
    inputs.map(<[u8]>::len).filter(|&len| len > MAX_INPUT_BYTES).sum()
}

fn served_tick_limit(input_limit: usize) -> usize {
    // Always room for a maximum-sized input and at least a packet's worth
    // of ordinary entries, even if some slots changed this tick.
    input_limit + TICK_BUDGET + ENTRY + 4
}

/// The delay a client starts with, before the server measured it.
const START_DELAY: u32 = 3;
const FLAG_LOADED: u8 = 1;
const FLAG_CAUGHT_UP: u8 = 2;
/// `REJECT` reasons the classic session doesn't send.
const DROPPED_SILENT: u8 = 3;
const DROPPED_BEHIND: u8 = 4;
const DROPPED_DESYNC: u8 = 5;
const DROPPED_INPUT_LIMIT: u8 = 6;
const DROPPED_HISTORY_LIMIT: u8 = 7;

/// How a server-ordered session ([`Lockstep::serve`]) runs: how many players,
/// whether the server plays, how far behind a client may fall and the
/// range of input delays the server picks from.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::{Lockstep, ServeOptions};
/// let options = ServeOptions::default()
///     .with_max_players(64)
///     .with_dedicated(true)
///     .with_max_behind(300);
/// let server = Lockstep::serve("127.0.0.1:0", options).unwrap();
/// assert_eq!(server.players(), 64);
/// assert!(!server.has_player());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServeOptions {
    /// Player slots (1 to [`MAX_SERVED_PLAYERS`]; default 64). The server's
    /// own player, if it has one, takes slot 0.
    pub max_players: usize,
    /// The server plays no player of its own (default false): every slot
    /// is for clients, and the server only orders, runs and checks the
    /// simulation, such as a headless server under
    /// `Game::run_server`.
    pub dedicated: bool,
    /// A client that has caught up once and then falls more than this many
    /// ticks behind the server is dropped (default 600, 10 s at 60 Hz):
    /// [`PlayerDrop`] on the server, [`PlayerChange::Left`] on every peer,
    /// and the client is lost with a reason that says so. It can rejoin
    /// with its token ([`Lockstep::rejoin`]).
    pub max_behind: u64,
    /// The input delay the server gives any client is at least this many
    /// ticks (default 1).
    pub min_input_delay: u32,
    /// And at most this many (default 32, at most 64).
    pub max_input_delay: u32,
    /// The server picks each client's input delay again every this many
    /// ticks (default 30), from the round trip it measured and whether the
    /// client's inputs came late.
    pub renegotiate_every: u32,
    /// Bytes in one player's input (default 64 KiB, from
    /// [`MAX_INPUT_BYTES`] through [`MAX_SERVED_INPUT_BYTES`]).
    pub max_input_bytes: usize,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            max_players: 64,
            dedicated: false,
            max_behind: 600,
            min_input_delay: 1,
            max_input_delay: 32,
            renegotiate_every: 30,
            max_input_bytes: 64 * 1024,
        }
    }
}

impl ServeOptions {
    /// The defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// Sets [`max_players`](Self::max_players).
    #[must_use]
    pub fn with_max_players(mut self, players: usize) -> Self {
        self.max_players = players;
        self
    }
    /// Sets [`dedicated`](Self::dedicated).
    #[must_use]
    pub fn with_dedicated(mut self, dedicated: bool) -> Self {
        self.dedicated = dedicated;
        self
    }
    /// Sets [`max_behind`](Self::max_behind).
    #[must_use]
    pub fn with_max_behind(mut self, ticks: u64) -> Self {
        self.max_behind = ticks;
        self
    }
    /// Sets [`min_input_delay`](Self::min_input_delay) and
    /// [`max_input_delay`](Self::max_input_delay); equal values fix the delay.
    #[must_use]
    pub fn with_input_delay(mut self, min: u32, max: u32) -> Self {
        self.min_input_delay = min;
        self.max_input_delay = max;
        self
    }
    /// Sets [`renegotiate_every`](Self::renegotiate_every).
    #[must_use]
    pub fn with_renegotiate_every(mut self, ticks: u32) -> Self {
        self.renegotiate_every = ticks;
        self
    }

    /// Sets [`max_input_bytes`](Self::max_input_bytes) for every player.
    #[must_use]
    pub fn with_max_input_bytes(mut self, bytes: usize) -> Self {
        self.max_input_bytes = bytes;
        self
    }

    /// What is wrong with these options, if anything.
    fn problem(&self) -> Option<String> {
        let least = if self.dedicated { 1 } else { 2 };
        if !(least..=MAX_SERVED_PLAYERS).contains(&self.max_players) {
            return Some(format!(
                "ServeOptions: expected {least} to {MAX_SERVED_PLAYERS} players{}, got {}",
                if self.dedicated {
                    ""
                } else {
                    " (the server's own counts)"
                },
                self.max_players
            ));
        }
        if self.min_input_delay > self.max_input_delay || self.max_input_delay > MAX_DELAY {
            return Some(format!(
                "ServeOptions: the input delay range must be min <= max <= {MAX_DELAY}, got {} to {}",
                self.min_input_delay, self.max_input_delay
            ));
        }
        if self.max_behind == 0 {
            return Some("ServeOptions: max_behind must be at least 1 tick".into());
        }
        if !(MAX_INPUT_BYTES..=MAX_SERVED_INPUT_BYTES).contains(&self.max_input_bytes) {
            return Some(format!(
                "ServeOptions: max_input_bytes must be {MAX_INPUT_BYTES} to {MAX_SERVED_INPUT_BYTES}, got {}",
                self.max_input_bytes
            ));
        }
        None
    }
}

/// One of this client's inputs that went to the server and hasn't run yet
/// ([`Lockstep::pending_inputs`]), so the game can show the action at once.
///
/// Its [`tick`](Self::tick) is the one the client asked for until the
/// server put the input into a tick ([`scheduled`](Self::scheduled)); then
/// it is the tick the input runs in, on every peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingInput {
    id: u64,
    tick: u64,
    scheduled: bool,
    bytes: Vec<u8>,
}

impl PendingInput {
    /// The input's number: this client's inputs are numbered 0, 1, 2, ...
    /// in the order they were sent.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }
    /// The tick the input runs in: asked for, or, once
    /// [`scheduled`](Self::scheduled), final.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.tick
    }
    /// The server put the input into a tick: [`tick`](Self::tick) is final.
    #[must_use]
    pub fn scheduled(&self) -> bool {
        self.scheduled
    }
    /// The input, as set with [`Lockstep::set_input_bytes`].
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// The input decoded, as set with [`Lockstep::set_input`].
    #[must_use]
    pub fn input<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.bytes).ok()
    }
}

/// Why a server dropped a player ([`PlayerDrop`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DropReason {
    /// The client ran `behind` ticks behind the server, more than
    /// [`ServeOptions::max_behind`] (`limit`).
    FellBehind {
        /// Ticks the client was behind.
        behind: u64,
        /// The limit it went past.
        limit: u64,
    },
    /// The client sent nothing for longer than [`Lockstep::timeout`].
    Silent(Duration),
    /// The client's game differed from the server's again after the
    /// `resyncs` resyncs [`Lockstep::resyncs`] allows.
    Desynced {
        /// Resyncs the client had.
        resyncs: u32,
    },
    /// The client declared an input larger than the server's limit.
    InputTooLarge {
        /// The declared number of bytes.
        bytes: usize,
        /// The server's maximum input size in bytes.
        limit: usize,
    },
    /// The client lagged far enough to fill the server's large-tick history.
    TickHistoryLimit,
}

/// A player the server of a server-ordered session dropped in the current
/// tick ([`Lockstep::drops`]): every peer sees [`PlayerChange::Left`] for them
/// in it, and the client is lost with the reason.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::{DropReason, PlayerDrop};
/// # fn sim(ctx: &mut ponko::prelude::Ctx) {
/// for drop in ctx.net.lockstep.drops() {
///     eprintln!("{drop}");
///     if let DropReason::FellBehind { behind, .. } = drop.reason {
///         let _ = (drop.player, behind);
///     }
/// }
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerDrop {
    /// Whose slot went vacant.
    pub player: usize,
    /// Why.
    pub reason: DropReason,
}

impl std::fmt::Display for PlayerDrop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.reason {
            DropReason::FellBehind { behind, limit } => write!(
                f,
                "dropped player {}: it fell {behind} ticks behind (the limit is {limit})",
                self.player
            ),
            DropReason::Silent(quiet) => write!(f, "dropped player {}: silent for {quiet:?}", self.player),
            DropReason::Desynced { resyncs } => write!(
                f,
                "dropped player {}: its game desynced again after {resyncs} resyncs",
                self.player
            ),
            DropReason::InputTooLarge { bytes, limit } => write!(
                f,
                "dropped player {}: its input was {bytes} bytes (the limit is {limit})",
                self.player
            ),
            DropReason::TickHistoryLimit => write!(
                f,
                "dropped player {}: it fell behind the server's large-tick history",
                self.player
            ),
        }
    }
}

/// What the server of a server-ordered session knows about one client's
/// link ([`Lockstep::player_link`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerLink {
    /// The smoothed round trip: from a package leaving the server until
    /// the client's answer came back, the client's frame included.
    /// Zero until measured.
    pub rtt: Duration,
    /// The input delay the server gave the client, in ticks.
    pub input_delay: u32,
    /// Ticks the client is behind the server, as it last said.
    pub behind: u64,
    /// The client's inputs the server put into a later tick than asked.
    pub late_inputs: u64,
    /// Still downloading the state or catching up (after joining, or
    /// while it takes the server's state again after a desync).
    pub joining: bool,
    /// Times the server made it take its state again after a desync
    /// ([`Lockstep::resyncs`]).
    pub resyncs: u32,
}

/// Who is present: a bit per slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Roster([u64; MAX_SERVED_PLAYERS / 64]);

impl Roster {
    fn get(&self, p: usize) -> bool {
        p < MAX_SERVED_PLAYERS && self.0[p / 64] >> (p % 64) & 1 != 0
    }
    fn set(&mut self, p: usize, on: bool) {
        if p < MAX_SERVED_PLAYERS {
            if on {
                self.0[p / 64] |= 1 << (p % 64);
            } else {
                self.0[p / 64] &= !(1 << (p % 64));
            }
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        for w in self.0 {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
    fn read(bytes: &[u8]) -> Roster {
        let mut r = Roster::default();
        for (w, b) in r.0.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *w = u64::from_le_bytes(*b);
        }
        r
    }
}

/// One entry of a tick's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry<'a> {
    Joined,
    Left,
    StartOver,
    Input(&'a [u8]),
}

/// The entries of a tick's body, until it ends or is cut off.
fn entries(body: &[u8]) -> impl Iterator<Item = (usize, Entry<'_>)> {
    let mut r = Reader(body);
    std::iter::from_fn(move || read_entry(&mut r))
}

fn read_entry<'a>(r: &mut Reader<'a>) -> Option<(usize, Entry<'a>)> {
    let player = usize::from(r.u16()?);
    let entry = match r.u16()? {
        JOINED => Entry::Joined,
        LEFT => Entry::Left,
        START_OVER => Entry::StartOver,
        LARGE => {
            let len = r.u32()? as usize;
            Entry::Input(r.take(len)?)
        }
        len => Entry::Input(r.take(usize::from(len))?),
    };
    Some((player, entry))
}

fn valid_body(body: &[u8], players: usize, input_limit: usize) -> bool {
    let mut r = Reader(body);
    let mut inputs = Roster::default();
    let mut joined = Roster::default();
    let mut left = Roster::default();
    let mut start_over = Roster::default();
    while !r.0.is_empty() {
        let Some((player, entry)) = read_entry(&mut r) else {
            return false;
        };
        if player >= players {
            return false;
        }
        let seen = match entry {
            Entry::Input(data) if data.is_empty() || data.len() > input_limit => return false,
            Entry::Input(_) => &mut inputs,
            Entry::Joined => &mut joined,
            Entry::Left => &mut left,
            Entry::StartOver if player != 0 => return false,
            Entry::StartOver => &mut start_over,
        };
        if seen.get(player) {
            return false;
        }
        seen.set(player, true);
    }
    true
}

fn push_entry(body: &mut Vec<u8>, player: usize, len: u16) {
    body.extend_from_slice(&(player as u16).to_le_bytes());
    body.extend_from_slice(&len.to_le_bytes());
}

/// What the systems read in a tick, filled from its body: the same on
/// every peer, as every peer applies the same bytes.
struct TickView<'a> {
    current: &'a mut [Vec<u8>],
    /// Players whose input in `current` isn't empty.
    filled: &'a mut Vec<usize>,
    present: &'a mut Roster,
    changes: &'a mut Vec<PlayerChange>,
}

/// Fills `view`; returns whether every peer starts over after the tick.
fn apply(body: &[u8], view: TickView) -> bool {
    let mut start_over = false;
    for p in view.filled.drain(..) {
        if let Some(c) = view.current.get_mut(p) {
            c.clear();
        }
    }
    view.changes.clear();
    for (player, entry) in entries(body) {
        if player >= view.current.len() {
            continue;
        }
        match entry {
            Entry::Joined => {
                view.present.set(player, true);
                view.changes.push(PlayerChange::Joined(player));
            }
            Entry::Left => {
                view.present.set(player, false);
                view.changes.push(PlayerChange::Left(player));
            }
            Entry::StartOver => start_over = true,
            Entry::Input(data) => {
                let c = &mut view.current[player];
                c.clear();
                c.extend_from_slice(data);
                view.filled.push(player);
            }
        }
    }
    start_over
}

/// A server-ordered session: the server, or a client of one.
pub(super) enum Served {
    Server(Box<Server>),
    Client(Box<Client>),
}

impl Served {
    pub(super) fn clear_fragments(&mut self) {
        if let Served::Client(c) = self {
            c.clear_ticks();
            c.order_parts = None;
        }
    }

    pub(super) fn transport(&self) -> &dyn Transport {
        match self {
            Served::Server(s) => &*s.transport,
            Served::Client(c) => &*c.transport,
        }
    }
    pub(super) fn transport_mut(&mut self) -> &mut dyn Transport {
        match self {
            Served::Server(s) => &mut *s.transport,
            Served::Client(c) => &mut *c.transport,
        }
    }
    pub(super) fn stats(&self) -> LockstepStats {
        match self {
            Served::Server(s) => s.stats,
            Served::Client(c) => c.stats,
        }
    }
    pub(super) fn stats_mut(&mut self) -> &mut LockstepStats {
        match self {
            Served::Server(s) => &mut s.stats,
            Served::Client(c) => &mut c.stats,
        }
    }
    pub(super) fn token(&self) -> Option<u64> {
        match self {
            Served::Server(_) => None,
            Served::Client(c) => Some(c.token).filter(|&t| t != 0),
        }
    }
    pub(super) fn is_present(&self, player: usize) -> bool {
        match self {
            Served::Server(s) => s.present.get(player),
            Served::Client(c) => c.present.get(player),
        }
    }
    pub(super) fn backlog(&self) -> u64 {
        match self {
            Served::Client(c) if c.loaded => c.have - c.base,
            _ => 0,
        }
    }
    pub(super) fn join_progress(&self) -> Option<JoinProgress> {
        let Served::Client(c) = self else { return None };
        if c.caught_up {
            return None;
        }
        let (received, total) = c.download.as_ref().map_or((0, 0), |d| (d.received(), d.total()));
        Some(JoinProgress {
            received: if c.loaded || c.downloaded.is_some() {
                total.max(received)
            } else {
                received
            },
            total,
            behind: if c.loaded { c.have - c.base } else { 0 },
        })
    }
    pub(super) fn begin(&mut self, seed: u64) {
        if let Served::Server(s) = self {
            s.seed = seed;
        }
    }
    pub(super) fn pace(&mut self, hz: u32) {
        if let Served::Server(s) = self {
            s.tick_len = Duration::from_secs_f64(1.0 / f64::from(hz.max(1)));
        }
    }
}

/// An input waiting in the server for a tick.
struct Queued {
    /// The tick the client asked for.
    tick: u64,
    data: Vec<u8>,
}

/// A client, as the server sees it.
struct Remote {
    addr: SocketAddr,
    /// The client's nonce, from its hello.
    nonce: u64,
    player: usize,
    connection: u32,
    /// Its slot counts from a capture on; before, it waits for one.
    member: bool,
    /// The state on its way to it, until it loaded it.
    transfer: Option<Box<join::Transfer>>,
    /// Who was present before the captured tick.
    roster: Roster,
    last_heard: Instant,
    /// It has every tick before this one.
    acked: u64,
    /// We sent every tick before this one at least once.
    sent: u64,
    /// When to resend what it hasn't acknowledged.
    retx_at: Option<Instant>,
    rto: Duration,
    last_sent: Option<Instant>,
    /// Inputs arrived that it doesn't know we have.
    ack_due: bool,
    /// The next tick it runs, as it last said.
    ran: u64,
    loaded: bool,
    caught_up: bool,
    /// The number of the next input we take from it.
    next_seq: u32,
    inputs: VecDeque<Queued>,
    queued_large: usize,
    order_parts: Option<Parts>,
    order_ack_due: bool,
    tick_parts: Option<Box<join::Transfer>>,
    /// Smoothed round trip and its variation, in seconds.
    srtt: Option<f64>,
    rttvar: f64,
    delay: u32,
    /// Its inputs that went into a later tick than they asked for.
    late: u64,
    /// Its inputs that came after their tick was built, since the delay
    /// was last chosen.
    late_window: u32,
    /// The capture it was given (joining or resyncing).
    capture: u32,
    /// Its game differs from ours: no more comparing until it resynced.
    diverged: bool,
    /// It waits for a capture to resync from.
    resync_wanted: bool,
    /// Resyncs it was given; its checks and `ORDERS` from before the last
    /// are stale.
    resyncs: u32,
    /// Our check that differed from its, until it answered the `RESYNC`
    /// (with when we sent that last).
    resync_check: Option<(Box<Check>, Option<Instant>)>,
    /// Pacing of the state's chunks: the window (chunks in flight), the
    /// slow-start threshold, chunks it may send now, when they were last
    /// added to, and when the window was last cut.
    window: f64,
    threshold: f64,
    tokens: f64,
    paced_at: Option<Instant>,
    cut_at: Option<Instant>,
}

impl Remote {
    fn new(addr: SocketAddr, player: usize, delay: u32, now: Instant) -> Remote {
        Remote {
            addr,
            nonce: 0,
            player,
            connection: 0,
            member: false,
            transfer: None,
            roster: Roster::default(),
            last_heard: now,
            acked: 0,
            sent: 0,
            retx_at: None,
            rto: MIN_RTO * 4,
            last_sent: None,
            ack_due: false,
            ran: 0,
            loaded: false,
            caught_up: false,
            next_seq: 0,
            inputs: VecDeque::with_capacity(QUEUE_ROOM),
            queued_large: 0,
            order_parts: None,
            order_ack_due: false,
            tick_parts: None,
            srtt: None,
            rttvar: 0.0,
            delay,
            late: 0,
            late_window: 0,
            capture: 0,
            diverged: false,
            resync_wanted: false,
            resyncs: 0,
            resync_check: None,
            window: FIRST_WINDOW,
            threshold: WINDOW as f64,
            tokens: FIRST_WINDOW,
            paced_at: None,
            cut_at: None,
        }
    }

    fn queue(&mut self, tick: u64, data: Vec<u8>, built: u64) {
        self.next_seq = self.next_seq.wrapping_add(1);
        self.ack_due = true;
        if tick < built {
            self.late_window = self.late_window.saturating_add(1);
        }
        if data.len() > MAX_INPUT_BYTES {
            self.queued_large += data.len();
        }
        self.inputs.push_back(Queued { tick, data });
    }

    /// Its smoothed round trip, or a guess before it was measured, in
    /// seconds.
    fn rtt(&self) -> f64 {
        self.srtt.unwrap_or(0.1).max(0.001)
    }

    /// A transfer acknowledged `fresh` chunks anew: the window grows, by as
    /// many while it is small, then by one per window's worth.
    fn grow(&mut self, fresh: u32) {
        let fresh = f64::from(fresh);
        self.window += if self.window < self.threshold {
            fresh
        } else {
            fresh / self.window
        };
        self.window = self.window.min(WINDOW as f64);
    }

    /// Chunks had to be sent again: the window halves, once per round trip.
    fn cut(&mut self, now: Instant) {
        let rtt = Duration::from_secs_f64(self.rtt());
        if self.cut_at.is_none_or(|t| now - t >= rtt) {
            self.threshold = (self.window / 2.0).max(LEAST_WINDOW);
            self.window = self.threshold;
            self.cut_at = Some(now);
        }
    }

    /// Chunks it may get now: the window spread over the round trip, with
    /// bursts of a few milliseconds' worth at most.
    fn pace(&mut self, now: Instant) -> usize {
        // A little faster than the window per round trip, so the window,
        // not the pacing, limits a link that keeps up.
        let rate = 1.25 * self.window / self.rtt();
        if let Some(at) = self.paced_at {
            let most = (rate * 0.004).clamp(FIRST_WINDOW, WINDOW as f64);
            self.tokens = (self.tokens + (now - at).as_secs_f64() * rate).min(most);
        }
        self.paced_at = Some(now);
        self.tokens.max(0.0) as usize
    }

    /// The base resend timeout from the round trip.
    fn base_rto(&self, tick_len: Duration) -> Duration {
        let rtt = self.srtt.map_or(0.1, |s| s + 4.0 * self.rttvar);
        (Duration::from_secs_f64(rtt) + tick_len).clamp(MIN_RTO, MAX_RTO)
    }

    /// The input delay its round trip needs: the ticks an input takes to
    /// reach the server from when the client got the newest tick, and one
    /// more for the tick the server is building.
    fn needed_delay(&self, tick_len: Duration, options: &ServeOptions) -> u32 {
        let Some(srtt) = self.srtt else {
            return self.delay;
        };
        let ticks = ((srtt + 4.0 * self.rttvar) / tick_len.as_secs_f64().max(1e-6)).ceil() as u32 + 1;
        let mut delay = ticks.clamp(options.min_input_delay, options.max_input_delay);
        if self.late_window > 0 {
            delay = delay.max(self.delay + 1);
        }
        delay.clamp(options.min_input_delay, options.max_input_delay)
    }
}

/// The server of a server-ordered session.
pub(super) struct Server {
    pub(super) transport: Box<dyn Transport>,
    options: ServeOptions,
    seed: u64,
    secret: u64,
    tick_len: Duration,
    epoch: Instant,
    /// Sorted by player.
    remotes: Vec<Remote>,
    /// Each slot's rejoin token (0: never had a player).
    tokens: Vec<u64>,
    /// The bodies of the ticks built, from `base`, while a client may need them.
    ticks: VecDeque<Vec<u8>>,
    large_bytes: usize,
    /// The last tick too large for one packet.
    last_large: Option<u64>,
    base: u64,
    spare: Vec<Vec<u8>>,
    spare_inputs: Vec<Vec<u8>>,
    /// When the clock started, at which tick.
    clock: Option<(Instant, u64)>,
    /// The server's own player's inputs (not dedicated).
    host: VecDeque<Queued>,
    /// Players joining or leaving in the next tick built.
    joined: Vec<usize>,
    left: Vec<usize>,
    /// Players dropped for the tick built last.
    drops: Vec<PlayerDrop>,
    /// Players dropped since, for the next tick built.
    dropping: Vec<PlayerDrop>,
    /// Where the next tick starts taking inputs, so no player always goes first.
    rotate: usize,
    joins: u32,
    capture_wanted: bool,
    /// A capture needs a tick after which every peer starts over; this one
    /// is.
    waits_for_start_over: bool,
    start_over: bool,
    capturing: Option<join::Capture>,
    /// The capture joiners and resyncs share now, if any.
    share: Option<Shared>,
    /// (bytes, encoding time) of the capture that finished last.
    finished_capture: Option<(u64, Duration)>,
    /// Resyncs a client gets before a desync drops it ([`Lockstep::resyncs`]).
    pub(super) max_resyncs: u32,
    /// Which client gets state chunks first in the next flush.
    chunks_first: usize,
    /// Addresses dropped lately, with the refusal they get when they send.
    dropped: VecDeque<(SocketAddr, u64, u8, u64, u64)>,
    /// Checks the addresses of joiners, where the transport doesn't.
    gate: Option<Box<gate::Gate>>,
    own_checks: VecDeque<Check>,
    their_checks: VecDeque<(usize, Check)>,
    out: Vec<u8>,
    buf: Vec<u8>,
    due: Vec<u32>,
    stats: LockstepStats,
    present: Roster,
    filled: Vec<usize>,
}

/// A capture that clients joining or resyncing about the same time share.
struct Shared {
    id: u32,
    /// The state is from before this tick.
    tick: u64,
    /// Who was present before it.
    roster: Roster,
    /// The blob, once encoded.
    bytes: Option<std::sync::Arc<Vec<u8>>>,
}

/// What the server's tick needs of the `Lockstep` around it.
struct ServerTurn<'a> {
    /// The game has bodies.
    start_over_for_joins: bool,
    starting_over: &'a mut bool,
    current: &'a mut [Vec<u8>],
    changes: &'a mut Vec<PlayerChange>,
    pending: &'a mut Vec<u8>,
    checksum_every: u32,
    timeout: Duration,
}

impl Server {
    fn new(transport: Box<dyn Transport>, options: ServeOptions) -> Server {
        let mut present = Roster::default();
        if !options.dedicated {
            present.set(0, true);
        }
        Server {
            transport,
            options,
            seed: 0,
            secret: random_secret(),
            tick_len: Duration::from_secs_f64(1.0 / 60.0),
            epoch: Instant::now(),
            remotes: Vec::new(),
            tokens: vec![0; options.max_players],
            ticks: VecDeque::with_capacity(4 * POOL),
            large_bytes: 0,
            last_large: None,
            base: 0,
            spare: tick_buffers(),
            spare_inputs: input_buffers(POOL),
            clock: None,
            host: VecDeque::with_capacity(QUEUE_ROOM),
            joined: Vec::new(),
            left: Vec::new(),
            drops: Vec::new(),
            dropping: Vec::new(),
            rotate: 0,
            joins: 0,
            capture_wanted: false,
            waits_for_start_over: false,
            start_over: false,
            capturing: None,
            share: None,
            finished_capture: None,
            max_resyncs: 0,
            chunks_first: 0,
            dropped: VecDeque::new(),
            gate: None,
            own_checks: VecDeque::new(),
            their_checks: VecDeque::new(),
            out: Vec::with_capacity(PACKET),
            buf: vec![0; 64 * 1024],
            due: Vec::new(),
            stats: LockstepStats::default(),
            present,
            filled: Vec::new(),
        }
    }

    fn built(&self) -> u64 {
        self.base + self.ticks.len() as u64
    }

    /// Ticks a capture is shared for after its own ([`SHARE_FOR`]).
    fn share_ticks(&self) -> u64 {
        ((SHARE_FOR.as_secs_f64() / self.tick_len.as_secs_f64().max(1e-6)).ceil() as u64).min(MAX_KEPT / 4)
    }

    /// The server's own player number: 0, or past every slot if dedicated.
    fn me(&self) -> usize {
        if self.options.dedicated {
            self.options.max_players
        } else {
            0
        }
    }

    fn begin(&mut self, kind: u8) {
        self.out.clear();
        self.out.extend_from_slice(&MAGIC);
        self.out.push(VERSION);
        self.out.push(kind);
    }

    fn emit(&mut self, to: SocketAddr) {
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += self.out.len() as u64;
        self.transport.send(to, &self.out);
    }

    /// Milliseconds since the server started, never 0 (0 is "no stamp").
    fn stamp(&self, now: Instant) -> u32 {
        ((now - self.epoch).as_millis() % u128::from(u32::MAX - 1)) as u32 + 1
    }

    fn poll(&mut self, now: Instant, checksum_every: u32, log: &mut DesyncLog) {
        if let Some(e) = self.transport.error() {
            eprintln!("ponko lockstep: the server's transport failed: {e}");
        }
        while let Some((from, n)) = self.transport.recv(&mut self.buf) {
            let packet = std::mem::take(&mut self.buf);
            self.receive(from, &packet[..n], now, checksum_every, log);
            self.buf = packet;
        }
        while let Some((addr, why)) = self.transport.departed() {
            if let Some(i) = self.remotes.iter().position(|r| r.addr == addr) {
                eprintln!("ponko lockstep: player {} {why}", self.remotes[i].player);
                self.remove(i, None);
            }
        }
        if let Some(capture) = &mut self.capturing
            && let Some((bytes, encode)) = capture.poll()
        {
            let id = capture.id;
            self.finished_capture = Some((bytes.len() as u64, encode));
            let bytes = std::sync::Arc::new(bytes);
            for r in &mut self.remotes {
                if let Some(t) = r.transfer.as_mut().filter(|t| t.capture == id) {
                    t.ready(bytes.clone(), STATE_CHUNK);
                }
            }
            if let Some(share) = self.share.as_mut().filter(|s| s.id == id) {
                share.bytes = Some(bytes);
            }
            self.capturing = None;
        }
        // A capture is shared while it is encoded and for a while after;
        // then its memory goes with the last transfer that uses it.
        let late = self.built().saturating_sub(self.share_ticks());
        if self.capturing.is_none() && self.share.as_ref().is_some_and(|s| s.tick < late) {
            self.share = None;
        }
    }

    fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant, checksum_every: u32, log: &mut DesyncLog) {
        let mut r = Reader(packet);
        if r.take(4) != Some(&MAGIC[..]) || r.u8() != Some(VERSION) {
            return;
        }
        let Some(kind) = r.u8() else { return };
        let known = self.remotes.iter().position(|p| p.addr == from);
        if let Some(i) = known {
            self.remotes[i].last_heard = now;
        }
        match (kind, known) {
            (HELLO, _) => self.hello(from, r, now, checksum_every),
            (ORDERS, Some(i)) => self.orders(i, r, now, log),
            (ORDER_PART, Some(i)) => self.order_part(i, r),
            (PART_ACK, Some(i)) => {
                let (Some(connection), Some(tick), Some(epoch), Some(base), Some(bits)) =
                    (r.u32(), r.u64(), r.u64(), r.u32(), r.take(WINDOW / 8))
                else {
                    return;
                };
                let remote = &mut self.remotes[i];
                if remote.connection == connection
                    && u64::from(remote.resyncs) == epoch
                    && let Some(s) = remote.tick_parts.as_mut().filter(|s| s.tick == tick)
                {
                    s.ack(base, bits);
                }
            }
            (SNAP_ACK, Some(i)) => {
                let (Some(capture), Some(base), Some(bits)) = (r.u32(), r.u32(), r.take(WINDOW / 8)) else {
                    return;
                };
                let remote = &mut self.remotes[i];
                if let Some(t) = remote.transfer.as_mut().filter(|t| t.capture == capture) {
                    let fresh = t.ack(base, bits);
                    remote.grow(fresh);
                }
            }
            (CHECK, Some(i)) => {
                let Some(check) = Check::read(&mut r) else { return };
                let remote = &self.remotes[i];
                // From before its last resync, or while we don't compare.
                if check.epoch < remote.resyncs || remote.diverged || !remote.loaded {
                    return;
                }
                let player = remote.player;
                let own_checks = std::mem::take(&mut self.own_checks);
                match own_checks.iter().find(|c| c.tick == check.tick) {
                    Some(own) => self.compare(i, own, &check, log),
                    None => {
                        self.their_checks.push_back((player, check));
                        if self.their_checks.len() > 4 * MAX_SERVED_PLAYERS {
                            self.their_checks.pop_front();
                        }
                    }
                }
                self.own_checks = own_checks;
            }
            (BYE, Some(i)) if r.u64() == Some(self.remotes[i].nonce) => {
                eprintln!("ponko lockstep: player {} left", self.remotes[i].player);
                self.remove(i, None);
            }
            (ORDERS | ORDER_PART | SNAP_ACK | CHECK, None) => {
                // A client we dropped, still sending: tell it why.
                if let Some(&(_, nonce, why, behind, limit)) = self.dropped.iter().find(|d| d.0 == from) {
                    self.begin(REJECT);
                    self.out.extend_from_slice(&nonce.to_le_bytes());
                    self.out.push(why);
                    self.out.extend_from_slice(&behind.to_le_bytes());
                    self.out.extend_from_slice(&limit.to_le_bytes());
                    self.emit(from);
                }
            }
            _ => {}
        }
    }

    /// A client asks to join, or to rejoin its slot with a token.
    fn hello(&mut self, from: SocketAddr, mut r: Reader, now: Instant, checksum_every: u32) {
        let Some(hello) = gate::Hello::read(&mut r) else { return };
        let known = self.remotes.iter().any(|p| p.addr == from && p.nonce == hello.nonce);
        if !known && !self.transport.proves(from) {
            let gate = self.gate.get_or_insert_with(|| gate::Gate::new(now));
            if !gate.admits(now, from, &hello, &mut self.out) {
                if !self.out.is_empty() {
                    self.emit(from);
                }
                return;
            }
        }
        let rejoin = hello.rejoin;
        if hello.seed != self.seed {
            self.begin(REJECT);
            self.out.extend_from_slice(&hello.nonce.to_le_bytes());
            self.out.push(1);
            self.emit(from);
            return;
        }
        let mut there = self.remotes.iter().position(|p| p.addr == from);
        if let Some(i) = there.filter(|&i| self.remotes[i].nonce != hello.nonce) {
            // The player's game started over and has nothing yet of what the
            // old one acknowledged: it joins like anyone else.
            eprintln!("ponko lockstep: player {} started over", self.remotes[i].player);
            self.remove(i, None);
            there = None;
        }
        let i = match there {
            Some(i) => i,
            None => {
                let first = usize::from(!self.options.dedicated);
                let players = self.options.max_players;
                let mine = (first..players).find(|&s| rejoin != 0 && self.tokens[s] == rejoin);
                if let Some(slot) = mine
                    && let Some(old) = self.remotes.iter().position(|p| p.player == slot)
                {
                    eprintln!("ponko lockstep: player {slot} rejoined from {from}");
                    self.remove(old, None);
                }
                let taken = |s: usize| self.remotes.iter().any(|p| p.player == s);
                let free = (first..players).filter(|&s| !taken(s));
                let Some(slot) = mine.or_else(|| free.clone().find(|&s| self.tokens[s] == 0).or_else(|| free.min()))
                else {
                    self.begin(REJECT);
                    self.out.extend_from_slice(&hello.nonce.to_le_bytes());
                    self.out.push(2);
                    self.emit(from);
                    return;
                };
                self.dropped.retain(|d| d.0 != from);
                self.joins += 1;
                if mine.is_none() {
                    let n = u64::from(self.joins) << 16 | slot as u64;
                    self.tokens[slot] = join::checksum(&[self.secret.to_le_bytes(), n.to_le_bytes()].concat()) | 1;
                }
                let delay = START_DELAY.clamp(self.options.min_input_delay, self.options.max_input_delay);
                let mut remote = Remote::new(from, slot, delay, now);
                remote.connection = self.joins;
                remote.nonce = hello.nonce;
                // Room for its inputs in flight.
                let buffers = (POOL + self.options.max_players * QUEUE_ROOM / 2)
                    .saturating_sub(self.spare_inputs.len())
                    .min(QUEUE_ROOM / 2);
                self.spare_inputs.extend(input_buffers(buffers));
                let at = self.remotes.partition_point(|p| p.player < slot);
                self.remotes.insert(at, remote);
                self.capture_wanted = true;
                at
            }
        };
        let (player, delay) = (self.remotes[i].player, self.remotes[i].delay);
        self.begin(WELCOME);
        self.out.extend_from_slice(&hello.nonce.to_le_bytes());
        self.out.extend_from_slice(&(player as u16).to_le_bytes());
        self.out
            .extend_from_slice(&(self.options.max_players as u16).to_le_bytes());
        let me = self.me() as u16;
        self.out.extend_from_slice(&me.to_le_bytes());
        self.out.extend_from_slice(&delay.to_le_bytes());
        self.out.extend_from_slice(&checksum_every.to_le_bytes());
        self.out.extend_from_slice(&self.tokens[player].to_le_bytes());
        self.out
            .extend_from_slice(&(self.options.max_input_bytes as u32).to_le_bytes());
        self.out.extend_from_slice(&self.remotes[i].connection.to_le_bytes());
        self.emit(from);
    }

    /// A client's acknowledgements, progress and inputs.
    fn orders(&mut self, i: usize, mut r: Reader, now: Instant, log: &mut DesyncLog) {
        let (Some(have), Some(ran), Some(flags), Some(epoch), Some(echo), Some(first_seq), Some(count)) =
            (r.u64(), r.u64(), r.u8(), r.u32(), r.u32(), r.u32(), r.u8())
        else {
            return;
        };
        let stamp = self.stamp(now);
        let tick_len = self.tick_len;
        let built = self.built();
        let remote = &mut self.remotes[i];
        if !remote.member {
            return;
        }
        // Its progress counts only from its latest resync on: before, it
        // had ticks it no longer has.
        if epoch == remote.resyncs {
            // Never more than was built: a forged acknowledgement must not
            // let the server forget ticks the client lacks.
            let have = have.min(built);
            if have > remote.acked {
                remote.acked = have;
                remote.sent = remote.sent.max(have);
                if remote.tick_parts.as_ref().is_some_and(|s| s.tick < have) {
                    remote.tick_parts = None;
                }
                remote.rto = remote.base_rto(tick_len);
                remote.retx_at = (remote.acked < remote.sent).then(|| now + remote.rto);
            }
            remote.ran = remote.ran.max(ran.min(built));
            // It heard of its resync.
            if !remote.resync_wanted {
                remote.resync_check = None;
            }
            if flags & FLAG_LOADED != 0 && !remote.loaded {
                remote.loaded = true;
                remote.transfer = None;
                if remote.diverged {
                    // A resync is over: compare with it again.
                    remote.diverged = false;
                    if log.first.as_ref().is_some_and(|d| d.player == remote.player) {
                        log.first = None;
                    }
                }
            }
            remote.caught_up |= flags & FLAG_CAUGHT_UP != 0;
        }
        if echo != 0 {
            let ms = stamp.wrapping_sub(echo);
            // A stamp from the future or an hour ago: forged or stale.
            if ms < 3_600_000 {
                let sample = f64::from(ms) / 1000.0;
                match remote.srtt {
                    None => {
                        remote.srtt = Some(sample);
                        remote.rttvar = sample / 2.0;
                    }
                    Some(srtt) => {
                        remote.rttvar = 0.75 * remote.rttvar + 0.25 * (srtt - sample).abs();
                        remote.srtt = Some(0.875 * srtt + 0.125 * sample);
                    }
                }
            }
        }
        for k in 0..u32::from(count) {
            let (Some(tick), Some(len)) = (r.u64(), r.u16()) else {
                return;
            };
            let len = usize::from(len);
            let seq = first_seq.wrapping_add(k);
            if seq == remote.next_seq && len > self.options.max_input_bytes {
                self.remove(
                    i,
                    Some(DropReason::InputTooLarge {
                        bytes: len,
                        limit: self.options.max_input_bytes,
                    }),
                );
                return;
            }
            let Some(data) = r.take(len) else { return };
            if seq != remote.next_seq
                || len == 0
                || len > MAX_INPUT_BYTES
                || remote.inputs.len() >= MAX_QUEUED
                || remote.order_parts.is_some()
            {
                continue;
            }
            let mut buf = self
                .spare_inputs
                .pop()
                .unwrap_or_else(|| Vec::with_capacity(INPUT_ROOM));
            buf.clear();
            buf.extend_from_slice(data);
            remote.queue(tick, buf, built);
        }
    }

    fn order_part(&mut self, i: usize, mut r: Reader) {
        let (Some(connection), Some(seq), Some(tick), Some(total), Some(index)) =
            (r.u32(), r.u64(), r.u64(), r.u32(), r.u32())
        else {
            return;
        };
        let built = self.built();
        let remote = &mut self.remotes[i];
        if !remote.member || remote.connection != connection || u64::from(remote.next_seq) != seq {
            return;
        }
        let total = total as usize;
        let limit = self.options.max_input_bytes;
        if total > limit {
            self.remove(i, Some(DropReason::InputTooLarge { bytes: total, limit }));
            return;
        }
        if total <= MAX_INPUT_BYTES || remote.inputs.len() >= MAX_QUEUED || remote.queued_large + total > limit {
            return;
        }
        if Parts::put(&mut remote.order_parts, tick, total, index, r.0) {
            if let Some((tick, data)) = Parts::finish(&mut remote.order_parts) {
                remote.queue(tick, data, built);
                remote.order_ack_due = false;
            } else {
                remote.order_ack_due = true;
            }
        }
    }

    /// Takes client `i` out of the session: its slot is vacant from the
    /// next tick built.
    fn remove(&mut self, i: usize, reason: Option<DropReason>) {
        let r = self.remotes.remove(i);
        if r.member {
            if let Some(at) = self.joined.iter().position(|&p| p == r.player) {
                // Joins and leaves before anyone saw it.
                self.joined.swap_remove(at);
            } else {
                self.left.push(r.player);
            }
        }
        for q in r.inputs {
            recycle(&mut self.spare_inputs, q.data, MAX_INPUT_BYTES);
        }
        if let Some(reason) = reason {
            let drop = PlayerDrop {
                player: r.player,
                reason,
            };
            eprintln!("ponko lockstep: {drop}");
            let (why, behind, limit) = match reason {
                DropReason::FellBehind { behind, limit } => (DROPPED_BEHIND, behind, limit),
                DropReason::Silent(_) => (DROPPED_SILENT, 0, 0),
                DropReason::Desynced { resyncs } => (DROPPED_DESYNC, u64::from(resyncs), u64::from(self.max_resyncs)),
                DropReason::InputTooLarge { bytes, limit } => (DROPPED_INPUT_LIMIT, bytes as u64, limit as u64),
                DropReason::TickHistoryLimit => (DROPPED_HISTORY_LIMIT, 0, 0),
            };
            self.dropped.push_back((r.addr, r.nonce, why, behind, limit));
            if self.dropped.len() > MAX_SERVED_PLAYERS {
                self.dropped.pop_front();
            }
            self.dropping.push(drop);
            // Tell it now, too: it may never send again.
            self.begin(REJECT);
            self.out.extend_from_slice(&r.nonce.to_le_bytes());
            self.out.push(why);
            self.out.extend_from_slice(&behind.to_le_bytes());
            self.out.extend_from_slice(&limit.to_le_bytes());
            self.emit(r.addr);
        }
        if self.remotes.iter().all(|p| p.member && !p.resync_wanted) {
            self.capture_wanted = false;
        }
    }

    /// Our check against client `i`'s of the same tick: a desync is
    /// reported, and the client resyncs (or is dropped after the last).
    fn compare(&mut self, i: usize, own: &Check, theirs: &Check, log: &mut DesyncLog) {
        let me = self.me();
        let max = self.max_resyncs;
        let r = &mut self.remotes[i];
        let Some(d) = own.compare(theirs, r.player) else { return };
        log.found(d, own, theirs, me);
        r.diverged = true;
        // Only a client that runs ticks resyncs; one already loading the
        // state is checked when it has it.
        if max == 0 || !r.loaded || r.transfer.is_some() {
            return;
        }
        if r.resyncs >= max {
            let resyncs = r.resyncs;
            self.remove(i, Some(DropReason::Desynced { resyncs }));
            return;
        }
        r.resync_wanted = true;
        r.resync_check = Some((Box::new(own.copy()), None));
        self.capture_wanted = true;
    }

    fn ready(&mut self, tick: u64, now: Instant, turn: ServerTurn, log: &mut DesyncLog) -> bool {
        self.poll(now, turn.checksum_every, log);
        let (start, t0) = *self.clock.get_or_insert((now, tick));
        let since = tick.saturating_sub(t0);
        let due = start + self.tick_len.saturating_mul(u32::try_from(since).unwrap_or(u32::MAX));
        if now < due {
            self.flush(now);
            return false;
        }
        // Far behind its own clock (a long hitch, a paused game): start
        // over from now rather than run a burst of ticks.
        if now - due > Duration::from_secs(1) || tick < t0 || since > 1 << 20 {
            self.clock = Some((now, tick));
        }
        if self.ticks.is_empty() {
            self.base = tick;
        }
        self.check_remotes(now, tick, turn.timeout);
        // Dropped since the last tick (a desync found meanwhile, say), or
        // just now: they leave in this one.
        self.drops.clear();
        self.drops.append(&mut self.dropping);
        if self.options.dedicated {
            turn.pending.clear();
        } else if !turn.pending.is_empty() && self.host_has_room(turn.pending.len()) {
            let mut data = self
                .spare_inputs
                .pop()
                .unwrap_or_else(|| Vec::with_capacity(INPUT_ROOM));
            data.clear();
            data.extend_from_slice(turn.pending);
            self.host.push_back(Queued { tick, data });
            turn.pending.clear();
        }
        self.waits_for_start_over = turn.start_over_for_joins;
        self.start_over =
            turn.start_over_for_joins && self.capture_wanted && self.share.is_none() && self.capturing.is_none();
        self.build(tick);
        if let Some(body) = self.ticks.back() {
            *turn.starting_over = apply(
                body,
                TickView {
                    current: turn.current,
                    filled: &mut self.filled,
                    present: &mut self.present,
                    changes: turn.changes,
                },
            );
        }
        let every = self.options.renegotiate_every;
        if every != 0 && tick.is_multiple_of(u64::from(every)) {
            for r in &mut self.remotes {
                r.delay = r.needed_delay(self.tick_len, &self.options);
                r.late_window = 0;
            }
        }
        self.limit_history();
        self.flush(now);
        self.trim();
        true
    }

    /// Drops clients that went silent or fell too far behind, before tick
    /// `tick` is built, so that they leave in it.
    fn check_remotes(&mut self, now: Instant, tick: u64, timeout: Duration) {
        let limit = self.options.max_behind;
        let mut i = 0;
        while i < self.remotes.len() {
            let r = &self.remotes[i];
            let quiet = now - r.last_heard;
            if quiet > timeout {
                self.remove(i, Some(DropReason::Silent(quiet)));
                continue;
            }
            let behind = tick.saturating_sub(r.ran);
            if r.member && r.caught_up && behind > limit {
                self.remove(i, Some(DropReason::FellBehind { behind, limit }));
                continue;
            }
            i += 1;
        }
        // A client that never catches up (still joining) mustn't make the
        // server keep every tick forever.
        if let Some(i) = (0..self.remotes.len())
            .filter(|&i| self.remotes[i].member)
            .min_by_key(|&i| self.remotes[i].acked)
            && tick.saturating_sub(self.remotes[i].acked) > MAX_KEPT
        {
            let behind = tick.saturating_sub(self.remotes[i].ran);
            self.remove(
                i,
                Some(DropReason::FellBehind {
                    behind,
                    limit: MAX_KEPT,
                }),
            );
        }
    }

    /// Builds tick `tick`'s body: who leaves and joins, then one due input
    /// per player while the tick has room, starting with a different
    /// player every tick.
    fn build(&mut self, tick: u64) {
        let mut body = self.spare.pop().unwrap_or_else(|| Vec::with_capacity(TICK_BUDGET));
        body.clear();
        self.left.sort_unstable();
        self.joined.sort_unstable();
        for &p in &self.left {
            push_entry(&mut body, p, LEFT);
        }
        for &p in &self.joined {
            push_entry(&mut body, p, JOINED);
        }
        self.left.clear();
        self.joined.clear();
        if self.start_over {
            push_entry(&mut body, 0, START_OVER);
        }
        let host = usize::from(!self.options.dedicated);
        let n = self.remotes.len() + host;
        // A tick too large for one packet only once every client has the
        // last one: a player sending large commands waits for the slowest
        // download instead of every client falling further behind, and the
        // ticks in between stay packet-sized.
        let large_ok = self
            .last_large
            .is_none_or(|t| self.remotes.iter().all(|r| !r.member || r.acked > t));
        let limit = if large_ok {
            served_tick_limit(self.options.max_input_bytes)
        } else {
            TICK_BUDGET
        };
        if n > 0 {
            let start = self.rotate % n;
            self.rotate = self.rotate.wrapping_add(1);
            for k in 0..n {
                let at = (start + k) % n;
                if at == self.remotes.len() {
                    take_input(&mut self.host, 0, tick, &mut body, limit, &mut self.spare_inputs);
                    continue;
                }
                let r = &mut self.remotes[at];
                if !r.member {
                    continue;
                }
                if let Some((late, len)) =
                    take_input(&mut r.inputs, r.player, tick, &mut body, limit, &mut self.spare_inputs)
                {
                    if len > MAX_INPUT_BYTES {
                        r.queued_large -= len;
                    }
                    r.late += u64::from(late);
                }
            }
        }
        if body.len() > TICK_BUDGET {
            self.large_bytes += body.len();
            self.last_large = Some(tick);
        }
        self.ticks.push_back(body);
    }

    fn host_has_room(&self, len: usize) -> bool {
        let large = large_bytes(self.host.iter().map(|q| q.data.as_slice()));
        queue_room(self.host.len(), large, len, self.options.max_input_bytes)
    }

    /// Bounds the large history even when a client keeps answering without
    /// accepting ticks. Existing transfers keep their capture independently.
    fn limit_history(&mut self) {
        if self.large_bytes <= LARGE_HISTORY {
            return;
        }
        let mut bytes = self.large_bytes;
        let mut floor = self.base;
        for body in &self.ticks {
            floor += 1;
            if body.len() > TICK_BUDGET {
                bytes -= body.len();
            }
            if bytes <= LARGE_HISTORY {
                break;
            }
        }
        if self.share.as_ref().is_some_and(|s| s.tick < floor) {
            self.share = None;
        }
        let mut i = 0;
        while i < self.remotes.len() {
            let r = &self.remotes[i];
            if r.member && r.acked < floor {
                self.remove(i, Some(DropReason::TickHistoryLimit));
            } else {
                i += 1;
            }
        }
    }

    /// Sends every client what it lacks: new ticks, resends after a
    /// timeout, state chunks, or a packet with only acknowledgements.
    fn flush(&mut self, now: Instant) {
        let built = self.built();
        // State chunks first, a different client first each time, within
        // what one flush sends.
        let n = self.remotes.len();
        if n > 0 {
            let first = self.chunks_first % n;
            self.chunks_first = self.chunks_first.wrapping_add(1);
            let mut budget = CHUNKS_PER_FLUSH;
            for k in 0..n {
                let i = (first + k) % n;
                if self.remotes[i].member && self.remotes[i].transfer.is_some() {
                    self.send_chunks(i, now, &mut budget);
                }
            }
        }
        for i in 0..self.remotes.len() {
            if !self.remotes[i].member {
                continue;
            }
            if self.remotes[i].resync_check.is_some() && !self.remotes[i].resync_wanted {
                self.send_resync(i, now);
            }
            if self.remotes[i].order_ack_due {
                self.send_order_ack(i);
            }
            let r = &self.remotes[i];
            let (acked, sent) = (r.acked, r.sent);
            let mut wrote = false;
            // Resends don't wait for a flush without a new tick: a server
            // that builds a tick in every frame has none.
            if acked < sent && r.retx_at.is_some_and(|t| now >= t) {
                let end = self.send_ticks(i, acked, built, FLUSH_PACKETS, now);
                let r = &mut self.remotes[i];
                r.sent = sent.max(end);
                r.retx_at = Some(now + r.rto);
                // Nothing came back: wait longer before the next resend,
                // so a stalled client costs little.
                r.rto = (r.rto * 2).min(MAX_RTO);
                wrote = true;
            } else if sent < built {
                let end = self.send_ticks(i, sent, built, FLUSH_PACKETS, now);
                let r = &mut self.remotes[i];
                r.sent = end;
                if r.retx_at.is_none() {
                    r.retx_at = Some(now + r.rto);
                }
                wrote = true;
            }
            // The large tick it lacks goes in parts beside the others (the
            // server builds the next only once every client has it).
            let r = &self.remotes[i];
            if let Some(large) = self.last_large.filter(|&t| r.acked <= t && t < r.sent) {
                self.send_tick_parts(i, large, now);
            }
            let r = &self.remotes[i];
            if !wrote && (r.ack_due || r.last_sent.is_none_or(|t| now - t >= KEEPALIVE)) {
                self.send_ticks(i, sent, sent, 1, now);
            }
        }
    }

    fn send_order_ack(&mut self, i: usize) {
        self.begin(PART_ACK);
        let r = &mut self.remotes[i];
        r.order_ack_due = false;
        if let Some(parts) = &r.order_parts {
            let addr = r.addr;
            write_part_ack(&mut self.out, r.connection, u64::from(r.next_seq), 0, &parts.data);
            self.emit(addr);
        }
    }

    fn send_tick_parts(&mut self, i: usize, tick: u64, now: Instant) {
        let at = (tick - self.base) as usize;
        let len = self.ticks[at].len();
        let r = &mut self.remotes[i];
        let (addr, connection, epoch) = (r.addr, r.connection, u64::from(r.resyncs));
        let resend = r.base_rto(self.tick_len);
        let sender = r.tick_parts.get_or_insert_with(|| part_sender(tick, len));
        sender.due(now, PART_WINDOW, resend, FLUSH_PACKETS, &mut self.due);
        for k in 0..self.due.len() {
            let index = self.due[k];
            if let Some(range) = part(len, index) {
                self.begin(TICK_PART);
                write_part_id(&mut self.out, connection, tick, epoch);
                self.out.extend_from_slice(&(len as u32).to_le_bytes());
                self.out.extend_from_slice(&index.to_le_bytes());
                self.out.extend_from_slice(&self.ticks[at][range]);
                self.emit(addr);
            }
        }
    }

    /// Sends client `i` ticks `from..to` in up to `packets` packets (one
    /// with no tick if the range is empty); returns where it stopped.
    fn send_ticks(&mut self, i: usize, from: u64, to: u64, packets: usize, now: Instant) -> u64 {
        let stamp = self.stamp(now);
        let (addr, next_seq, delay) = {
            let r = &self.remotes[i];
            (r.addr, r.next_seq, r.delay)
        };
        let mut t = from.max(self.base);
        let base = self.base;
        let large = |ticks: &VecDeque<Vec<u8>>, t: u64| ticks[(t - base) as usize].len() > TICK_BUDGET;
        for k in 0..packets.max(1) {
            // A large tick goes in parts (`send_tick_parts`): the packets
            // around it skip it.
            while t < to && large(&self.ticks, t) {
                t += 1;
            }
            if k > 0 && t >= to {
                break;
            }
            self.begin(TICKS);
            self.out.extend_from_slice(&next_seq.to_le_bytes());
            self.out.push(delay.min(u32::from(u8::MAX)) as u8);
            self.out.extend_from_slice(&stamp.to_le_bytes());
            self.out.extend_from_slice(&t.to_le_bytes());
            let count_at = self.out.len();
            self.out.push(0);
            let mut count = 0u8;
            while t < to && count < u8::MAX {
                let body = &self.ticks[(t - self.base) as usize];
                if body.len() > TICK_BUDGET || self.out.len() + 2 + body.len() > PACKET {
                    break;
                }
                self.out.extend_from_slice(&(body.len() as u16).to_le_bytes());
                self.out.extend_from_slice(body);
                count += 1;
                t += 1;
            }
            self.out[count_at] = count;
            self.emit(addr);
            if t >= to {
                break;
            }
        }
        let r = &mut self.remotes[i];
        r.last_sent = Some(now);
        r.ack_due = false;
        t
    }

    /// Tells client `i` to take our state again (until it answers), with
    /// our check that differed from its.
    fn send_resync(&mut self, i: usize, now: Instant) {
        let r = &mut self.remotes[i];
        let Some(tick) = r.transfer.as_ref().map(|t| t.tick) else {
            return;
        };
        let Some((check, sent)) = r.resync_check.as_mut() else {
            return;
        };
        if sent.is_some_and(|t| now - t < RESEND) {
            return;
        }
        *sent = Some(now);
        let (addr, resyncs, capture) = (r.addr, r.resyncs, r.capture);
        self.out.clear();
        self.out.extend_from_slice(&MAGIC);
        self.out.extend([VERSION, RESYNC]);
        self.out.extend_from_slice(&resyncs.to_le_bytes());
        self.out.extend_from_slice(&capture.to_le_bytes());
        self.out.extend_from_slice(&tick.to_le_bytes());
        check.write(&mut self.out);
        self.emit(addr);
    }

    /// The chunks of client `i`'s state that are due, paced to its window
    /// and round trip, and at most `budget` (which they use up).
    fn send_chunks(&mut self, i: usize, now: Instant, budget: &mut usize) {
        let tick_len = self.tick_len;
        let r = &mut self.remotes[i];
        let roster = r.roster;
        let addr = r.addr;
        let Some(t) = r.transfer.as_ref() else { return };
        let Some(bytes) = t.bytes.clone() else { return };
        let most = r.pace(now).min(*budget);
        let resend = CHUNK_RESEND.max(r.base_rto(tick_len));
        let window = r.window as usize;
        let Some(t) = r.transfer.as_mut() else { return };
        let again = t.due(now, window, resend, most, &mut self.due);
        let (capture, tick) = (t.capture, t.tick);
        if again > 0 {
            r.cut(now);
        }
        r.tokens -= self.due.len() as f64;
        *budget -= self.due.len();
        for k in 0..self.due.len() {
            let index = self.due[k] as usize;
            let chunk = &bytes[index * STATE_CHUNK..((index + 1) * STATE_CHUNK).min(bytes.len())];
            self.begin(STATE);
            self.out.extend_from_slice(&capture.to_le_bytes());
            self.out.extend_from_slice(&tick.to_le_bytes());
            self.out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            self.out.extend_from_slice(&(index as u32).to_le_bytes());
            roster.write(&mut self.out);
            self.out.extend_from_slice(chunk);
            self.emit(addr);
        }
    }

    /// Forgets the ticks every client has.
    fn trim(&mut self) {
        let floor = self
            .remotes
            .iter()
            .filter(|r| r.member)
            .map(|r| r.acked)
            .min()
            .unwrap_or(u64::MAX)
            .min(self.built())
            // Ticks from a shared capture on, for those who join it later.
            .min(self.share.as_ref().map_or(u64::MAX, |s| s.tick));
        while self.base < floor {
            let Some(body) = self.ticks.pop_front() else { break };
            if body.len() > TICK_BUDGET {
                self.large_bytes -= body.len();
            }
            recycle(&mut self.spare, body, TICK_BUDGET);
            self.base += 1;
        }
    }

    /// After tick `tick` ran: gives clients waiting to join or resync a
    /// capture (they are present from the next tick), and compares checks.
    fn end_tick(&mut self, world: &World, tick: u64, mut end: EndTurn) {
        let agreed = !self.waits_for_start_over || self.start_over || self.share.is_some();
        if self.capture_wanted && agreed && (self.share.is_some() || self.capturing.is_none()) {
            self.capture_wanted = false;
            if self.share.is_none() {
                self.joins += 1;
                let game_only = end.sections.game_only;
                let sections = desync::game_sections(world, end.state_hash.as_deref_mut(), end.sections).to_vec();
                let capture = join::Capture::take(
                    self.joins,
                    world,
                    tick + 1,
                    0,
                    end.join_state.take(),
                    end.inline,
                    end.sections.engine.0,
                    sections,
                    game_only,
                );
                *end.join_stats = Some(join::JoinStats {
                    tick: tick + 1,
                    capture: capture.capture,
                    ..Default::default()
                });
                self.share = Some(Shared {
                    id: capture.id,
                    tick: tick + 1,
                    roster: self.present,
                    bytes: None,
                });
                self.capturing = Some(capture);
                // The ticks kept for the share have their buffers now, not
                // one by one as they are built.
                let more = (self.share_ticks() as usize + POOL).saturating_sub(self.spare.len());
                self.spare.reserve(more + self.ticks.len());
                self.spare.extend((0..more).map(|_| Vec::with_capacity(TICK_BUDGET)));
                let bodies = self.spare.len() + self.ticks.len();
                self.ticks.reserve(bodies);
            }
            self.attach();
        }
        self.check(world, tick, end);
    }

    /// Gives every client waiting to join or resync the shared capture: it
    /// runs from the capture's tick on, with every tick since sent again.
    fn attach(&mut self) {
        let Some(share) = &self.share else { return };
        let rto = MIN_RTO * 4;
        for r in &mut self.remotes {
            if r.member && !r.resync_wanted {
                continue;
            }
            if r.member {
                // Resyncing: its slot and inputs go on; it loads again.
                r.resync_wanted = false;
                r.resyncs += 1;
                r.loaded = false;
                r.caught_up = false;
            } else {
                r.member = true;
                self.joined.push(r.player);
            }
            let mut transfer = join::Transfer::new(share.id, share.tick);
            if let Some(bytes) = &share.bytes {
                transfer.ready(bytes.clone(), STATE_CHUNK);
            }
            r.transfer = Some(Box::new(transfer));
            r.capture = share.id;
            r.roster = share.roster;
            r.acked = share.tick;
            r.sent = share.tick;
            r.ran = share.tick;
            r.retx_at = None;
            r.tick_parts = None;
            r.rto = rto;
            r.window = FIRST_WINDOW;
            r.threshold = WINDOW as f64;
            r.tokens = FIRST_WINDOW;
            r.paced_at = None;
            r.cut_at = None;
        }
    }

    /// Every `checksum_every` ticks: our check, sent to every client that
    /// runs ticks and compared with theirs that came first.
    fn check(&mut self, world: &World, tick: u64, end: EndTurn) {
        let EndTurn {
            checksum_every,
            log,
            state_hash,
            sections,
            ..
        } = end;
        if checksum_every == 0 || !(tick + 1).is_multiple_of(u64::from(checksum_every)) {
            return;
        }
        let check = Check::of(world, tick, 0, state_hash, sections, log.dumps());
        self.begin(CHECK);
        check.write(&mut self.out);
        for i in 0..self.remotes.len() {
            if self.remotes[i].loaded {
                let addr = self.remotes[i].addr;
                self.emit(addr);
            }
        }
        let mut stored = std::mem::take(&mut self.their_checks);
        while let Some((player, theirs)) = stored.pop_front() {
            if theirs.tick > check.tick {
                self.their_checks.push_back((player, theirs));
                continue;
            }
            let Some(i) = self.remotes.iter().position(|r| r.player == player) else {
                continue;
            };
            let r = &self.remotes[i];
            if theirs.tick == check.tick && theirs.epoch >= r.resyncs && !r.diverged && r.loaded {
                self.compare(i, &check, &theirs, log);
            }
        }
        self.own_checks.push_back(check);
        if self.own_checks.len() > 16 {
            self.own_checks.pop_front();
        }
    }

    /// Every loaded client has every tick, or `end` passed.
    #[cfg(not(target_arch = "wasm32"))]
    fn settled(&self) -> bool {
        let built = self.built();
        self.remotes.iter().all(|r| !r.loaded || r.acked >= built)
    }

    fn player_link(&self, player: usize) -> Option<PlayerLink> {
        let r = self.remotes.iter().find(|r| r.player == player)?;
        Some(PlayerLink {
            rtt: r.srtt.map_or(Duration::ZERO, Duration::from_secs_f64),
            input_delay: r.delay,
            behind: if r.member {
                self.built().saturating_sub(r.ran)
            } else {
                0
            },
            late_inputs: r.late,
            joining: !(r.member && r.caught_up),
            resyncs: r.resyncs,
        })
    }
}

/// Moves the first of `queue`'s inputs that is due at `tick` into `body`
/// as `player`'s, if it fits. Returns whether it was late and its size.
fn take_input(
    queue: &mut VecDeque<Queued>,
    player: usize,
    tick: u64,
    body: &mut Vec<u8>,
    limit: usize,
    spare: &mut Vec<Vec<u8>>,
) -> Option<(bool, usize)> {
    let front = queue.front()?;
    let len = front.data.len();
    let large = len > MAX_INPUT_BYTES;
    if front.tick > tick || body.len() + ENTRY + 4 * usize::from(large) + len > limit {
        return None;
    }
    let q = queue.pop_front()?;
    if large {
        push_entry(body, player, LARGE);
        body.extend_from_slice(&(len as u32).to_le_bytes());
    } else {
        push_entry(body, player, len as u16);
    }
    body.extend_from_slice(&q.data);
    recycle(spare, q.data, MAX_INPUT_BYTES);
    Some((q.tick < tick, len))
}

/// What the end of a tick needs of the `Lockstep` around the session.
struct EndTurn<'a> {
    checksum_every: u32,
    log: &'a mut DesyncLog,
    state_hash: Option<&'a mut dyn StateHash>,
    sections: &'a mut StateSections,
    join_state: Option<&'a mut dyn join::JoinState>,
    join_stats: &'a mut Option<join::JoinStats>,
    /// Encode captures on the game thread (scripted tests).
    inline: bool,
}

/// A client of a server-ordered session.
pub(super) struct Client {
    pub(super) transport: Box<dyn Transport>,
    host: SocketAddr,
    player: usize,
    players: usize,
    token: u64,
    connection: u32,
    /// This session's nonce, from its hello.
    pub(super) nonce: u64,
    input_limit: usize,
    delay: u32,
    welcomed: Instant,
    connecting_since: Instant,
    last_heard: Instant,
    download: Option<join::Download>,
    downloaded: Option<(Vec<u8>, u64)>,
    /// Who was present before the captured tick.
    roster_at: Roster,
    /// The capture whose download completed.
    capture: u32,
    got_chunks: bool,
    last_ack: Option<Instant>,
    loaded: bool,
    loaded_at: Option<Instant>,
    caught_up: bool,
    /// Tick bodies from `base` (the next to run); `None` until arrived.
    ticks: VecDeque<Option<Vec<u8>>>,
    large_bytes: usize,
    tick_parts: Option<Parts>,
    tick_ack_due: bool,
    /// `base`, `have` and `scanned` count from the captured tick.
    known: bool,
    base: u64,
    /// The first tick not arrived.
    have: u64,
    /// Ticks searched for our own inputs.
    scanned: u64,
    spare: Vec<Vec<u8>>,
    /// The server has our inputs before this number.
    acked_seq: u32,
    next_seq: u32,
    /// Inputs sent and not run yet, by number.
    pending: Vec<PendingInput>,
    order_parts: Option<Box<join::Transfer>>,
    due: Vec<u32>,
    /// Buffers for their bytes.
    spare_inputs: Vec<Vec<u8>>,
    /// The tick the latest input asked for: each asks for a later one, so
    /// that two inputs given between two packages don't compete for a tick.
    last_asked: u64,
    new_input: bool,
    /// The server's latest time stamp, to send back once.
    echo: u32,
    sent_have: u64,
    last_sent: Option<Instant>,
    host_left: bool,
    error: Option<String>,
    own_checks: VecDeque<Check>,
    their_checks: VecDeque<Check>,
    out: Vec<u8>,
    buf: Vec<u8>,
    stats: LockstepStats,
    present: Roster,
    filled: Vec<usize>,
    /// The server's player number, which a desync names.
    server: usize,
    /// The capture this client loads or loaded (0: none yet).
    want: u32,
    /// Loaded a state once: a new one is a resync.
    ever_loaded: bool,
    /// The last resync the server asked for.
    resync_number: u32,
    /// Our game differs from the server's: no more comparing until a resync.
    diverged: bool,
}

impl Client {
    fn new(
        transport: Box<dyn Transport>,
        host: SocketAddr,
        player: usize,
        token: u64,
        delay: u32,
        now: Instant,
    ) -> Client {
        Client {
            transport,
            host,
            player,
            players: MAX_SERVED_PLAYERS,
            token,
            connection: 0,
            nonce: 0,
            input_limit: MAX_INPUT_BYTES,
            delay: delay.min(MAX_DELAY),
            welcomed: now,
            connecting_since: now,
            last_heard: now,
            download: None,
            downloaded: None,
            roster_at: Roster::default(),
            capture: 0,
            got_chunks: false,
            last_ack: None,
            loaded: false,
            loaded_at: None,
            caught_up: false,
            ticks: VecDeque::with_capacity(4 * POOL),
            large_bytes: 0,
            tick_parts: None,
            tick_ack_due: false,
            known: false,
            base: 0,
            have: 0,
            scanned: 0,
            spare: tick_buffers(),
            acked_seq: 0,
            next_seq: 0,
            pending: Vec::with_capacity(PENDING_ROOM),
            order_parts: None,
            due: Vec::new(),
            spare_inputs: input_buffers(PENDING_ROOM),
            last_asked: 0,
            new_input: false,
            echo: 0,
            sent_have: 0,
            last_sent: None,
            host_left: false,
            error: None,
            own_checks: VecDeque::new(),
            their_checks: VecDeque::new(),
            out: Vec::with_capacity(PACKET),
            buf: vec![0; 64 * 1024],
            stats: LockstepStats::default(),
            present: Roster::default(),
            filled: Vec::new(),
            server: 0,
            want: 0,
            ever_loaded: false,
            resync_number: 0,
            diverged: false,
        }
    }

    fn begin(&mut self, kind: u8) {
        self.out.clear();
        self.out.extend_from_slice(&MAGIC);
        self.out.push(VERSION);
        self.out.push(kind);
    }

    /// The server asked for resync `number`: our game differs from its
    /// (`check`, its check that differed, says where). Goes back to tick
    /// `tick` and loads capture `capture` there like a joiner; the server
    /// sends every tick from `tick` on again.
    fn resync(&mut self, number: u32, capture: u32, tick: u64, check: &Check, now: Instant, log: &mut DesyncLog) {
        self.resync_number = number;
        if !self.diverged {
            self.diverged = true;
            match self.own_checks.iter().find(|c| c.tick == check.tick) {
                Some(own) => {
                    if let Some(d) = own.compare(check, self.server) {
                        log.found(d, own, check, self.player);
                    }
                }
                None => eprintln!(
                    "ponko lockstep: the server found this game differs at tick {}",
                    check.tick
                ),
            }
        }
        self.loaded = false;
        self.caught_up = false;
        self.download = None;
        self.downloaded = None;
        // Not "I have it all" for a capture this resync may share.
        self.capture = 0;
        self.want = capture;
        self.welcomed = now;
        self.connecting_since = now;
        self.got_chunks = false;
        self.last_ack = None;
        self.clear_ticks();
        (self.base, self.have, self.scanned) = (tick, tick, tick);
        // Our inputs that ran before `tick` are in the state; those that
        // ran after it run again and are found again.
        let mut k = 0;
        while k < self.pending.len() {
            if self.pending[k].scheduled && self.pending[k].tick < tick {
                let p = self.pending.remove(k);
                recycle(&mut self.spare_inputs, p.bytes, MAX_INPUT_BYTES);
            } else {
                self.pending[k].scheduled = false;
                k += 1;
            }
        }
        // Say at once that we are on it.
        self.last_sent = None;
    }

    fn emit(&mut self) {
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += self.out.len() as u64;
        self.transport.send(self.host, &self.out);
    }

    fn poll(&mut self, now: Instant, log: &mut DesyncLog) {
        if let Some(e) = self.transport.error() {
            self.error.get_or_insert(e);
        }
        while let Some((from, n)) = self.transport.recv(&mut self.buf) {
            let packet = std::mem::take(&mut self.buf);
            self.receive(from, &packet[..n], now, log);
            self.buf = packet;
            if self.error.is_some() {
                break;
            }
        }
        while let Some((addr, why)) = self.transport.departed() {
            if addr == self.host {
                self.error.get_or_insert_with(|| format!("the server {why}"));
            }
        }
    }

    fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant, log: &mut DesyncLog) {
        let mut r = Reader(packet);
        if from != self.host || r.take(4) != Some(&MAGIC[..]) || r.u8() != Some(VERSION) {
            return;
        }
        let Some(kind) = r.u8() else { return };
        self.last_heard = now;
        match kind {
            STATE if !self.loaded && self.downloaded.is_none() => {
                let (Some(capture), Some(tick), Some(total), Some(index), Some(roster)) =
                    (r.u32(), r.u64(), r.u64(), r.u32(), r.take(ROSTER_BYTES))
                else {
                    return;
                };
                // Resyncing: only the capture the server named, from its tick.
                if self.ever_loaded && (capture != self.want || tick != self.base) {
                    return;
                }
                if self.download.as_ref().is_none_or(|d| d.capture != capture) {
                    let Some(d) = join::Download::new(capture, tick, total, STATE_CHUNK) else {
                        self.error = Some(format!(
                            "the server's state is {total} bytes, more than a joiner takes ({} at most)",
                            join::MAX_STATE
                        ));
                        return;
                    };
                    self.download = Some(d);
                    self.roster_at = Roster::read(roster);
                    self.want = capture;
                    if !self.ever_loaded {
                        // Ticks from the captured one on.
                        self.clear_ticks();
                        self.known = true;
                        self.base = tick;
                        self.have = tick;
                        self.scanned = tick;
                    }
                }
                let Some(d) = self.download.as_mut() else { return };
                if d.put(index, r.0, STATE_CHUNK) {
                    self.got_chunks = true;
                    self.connecting_since = now;
                }
                if d.done()
                    && let Some(d) = self.download.take()
                {
                    self.capture = d.capture;
                    let tick = d.tick;
                    self.downloaded = Some((d.into_bytes(), tick));
                }
            }
            TICKS => {
                if packet.len() > PACKET {
                    return;
                }
                let (Some(ack_seq), Some(delay), Some(stamp), Some(first), Some(count)) =
                    (r.u32(), r.u8(), r.u32(), r.u64(), r.u8())
                else {
                    return;
                };
                // Only forward, and never past what we sent.
                if ack_seq.wrapping_sub(self.acked_seq) <= self.next_seq.wrapping_sub(self.acked_seq) {
                    if ack_seq != self.acked_seq {
                        self.order_parts = None;
                    }
                    self.acked_seq = ack_seq;
                }
                self.delay = u32::from(delay).min(MAX_DELAY);
                if stamp != 0 {
                    self.echo = stamp;
                }
                if !self.known {
                    return;
                }
                for k in 0..u64::from(count) {
                    let Some(len) = r.u16() else { return };
                    let Some(body) = r.take(usize::from(len)) else { return };
                    let Some(tick) = first.checked_add(k) else { return };
                    if usize::from(len) > TICK_BUDGET || !valid_body(body, self.players, self.input_limit) {
                        return;
                    }
                    self.store(tick, body);
                    self.scan();
                }
            }
            TICK_PART => self.tick_part(r),
            PART_ACK => {
                let (Some(connection), Some(seq), Some(0), Some(base), Some(bits)) =
                    (r.u32(), r.u64(), r.u64(), r.u32(), r.take(WINDOW / 8))
                else {
                    return;
                };
                if connection == self.connection
                    && let Some(s) = self.order_parts.as_mut().filter(|s| s.tick == seq)
                {
                    s.ack(base, bits);
                }
            }
            RESYNC => {
                let (Some(number), Some(capture), Some(tick)) = (r.u32(), r.u32(), r.u64()) else {
                    return;
                };
                let Some(check) = Check::read(&mut r) else { return };
                // Only once, and only a resync we haven't started yet.
                if self.ever_loaded && number > self.resync_number {
                    self.resync(number, capture, tick, &check, now, log);
                }
            }
            CHECK => {
                let Some(check) = Check::read(&mut r) else { return };
                if self.diverged {
                    return;
                }
                match self.own_checks.iter().find(|c| c.tick == check.tick) {
                    Some(own) => {
                        if let Some(d) = own.compare(&check, self.server) {
                            log.found(d, own, &check, self.player);
                            self.diverged = true;
                        }
                    }
                    None => {
                        self.their_checks.push_back(check);
                        if self.their_checks.len() > 64 {
                            self.their_checks.pop_front();
                        }
                    }
                }
            }
            REJECT => {
                if r.u64() != Some(self.nonce) {
                    return;
                }
                let why = r.u8();
                let (behind, limit) = (r.u64().unwrap_or(0), r.u64().unwrap_or(0));
                self.error = Some(match why {
                    Some(DROPPED_BEHIND) => format!(
                        "the server dropped this player: it fell {behind} ticks behind (the limit is {limit}); \
                         rejoin with Lockstep::rejoin and the token"
                    ),
                    Some(DROPPED_SILENT) => "the server dropped this player (it went quiet for longer than the \
                                             timeout); rejoin with Lockstep::rejoin and the token"
                        .into(),
                    Some(DROPPED_DESYNC) => format!(
                        "the server dropped this player: its game desynced again after {behind} resyncs \
                         (the server allows {limit}, Lockstep::resyncs); rejoin with Lockstep::rejoin and the token"
                    ),
                    Some(DROPPED_INPUT_LIMIT) => format!(
                        "the server dropped this player: its input was {behind} bytes (the limit is {limit}); \
                         rejoin with Lockstep::rejoin and the token"
                    ),
                    Some(DROPPED_HISTORY_LIMIT) => "the server dropped this player: it fell behind the server's \
                                                    large-tick history; rejoin with Lockstep::rejoin and the token"
                        .into(),
                    Some(1) => "the server uses a different Game::seed".into(),
                    _ => "the session is full".into(),
                });
            }
            BYE => self.host_left |= r.u64() == Some(self.nonce),
            _ => {}
        }
    }

    fn tick_part(&mut self, mut r: Reader) {
        let (Some(connection), Some(tick), Some(epoch), Some(total), Some(index)) =
            (r.u32(), r.u64(), r.u64(), r.u32(), r.u32())
        else {
            return;
        };
        // Only for a tick still missing: the ticks after it come meanwhile.
        if !self.known
            || connection != self.connection
            || epoch != u64::from(self.resync_number)
            || tick < self.have
            || tick - self.base >= MAX_KEPT
            || self.ticks.get((tick - self.base) as usize).is_some_and(Option::is_some)
        {
            return;
        }
        let total = total as usize;
        let limit = served_tick_limit(self.input_limit);
        if total > limit {
            self.error = Some(format!("the server sent a {total}-byte tick (the limit is {limit})"));
            return;
        }
        if total <= TICK_BUDGET || self.large_bytes + total > LARGE_HISTORY {
            return;
        }
        if Parts::put(&mut self.tick_parts, tick, total, index, r.0) {
            self.tick_ack_due = true;
            if let Some((_, body)) = Parts::finish(&mut self.tick_parts) {
                self.tick_ack_due = false;
                if !valid_body(&body, self.players, self.input_limit) {
                    self.error = Some("the server sent an invalid fragmented tick".into());
                    return;
                }
                self.large_bytes += body.len();
                self.keep(tick, body);
                self.scan();
            }
        }
    }

    fn clear_ticks(&mut self) {
        for body in self.ticks.drain(..).flatten() {
            recycle(&mut self.spare, body, TICK_BUDGET);
        }
        self.large_bytes = 0;
        self.tick_parts = None;
        self.tick_ack_due = false;
    }

    /// Keeps tick `tick`'s body.
    fn store(&mut self, tick: u64, body: &[u8]) {
        if tick < self.have || tick - self.base >= MAX_KEPT || tick == u64::MAX {
            return;
        }
        let at = (tick - self.base) as usize;
        if self.ticks.get(at).is_some_and(Option::is_some) || self.tick_parts.as_ref().is_some_and(|p| p.tag == tick) {
            return;
        }
        let mut buf = self.spare.pop().unwrap_or_else(|| Vec::with_capacity(TICK_BUDGET));
        buf.clear();
        buf.extend_from_slice(body);
        self.keep(tick, buf);
    }

    fn keep(&mut self, tick: u64, body: Vec<u8>) {
        let at = (tick - self.base) as usize;
        while self.ticks.len() <= at {
            self.ticks.push_back(None);
        }
        self.ticks[at] = Some(body);
        while self
            .ticks
            .get((self.have - self.base) as usize)
            .is_some_and(Option::is_some)
        {
            self.have += 1;
        }
    }

    /// Finds our own inputs in the ticks that arrived since the last look:
    /// the server took them in order, so each is the oldest not scheduled yet.
    fn scan(&mut self) {
        while self.scanned < self.have {
            let at = (self.scanned - self.base) as usize;
            if let Some(Some(body)) = self.ticks.get(at) {
                for (player, entry) in entries(body) {
                    if player == self.player
                        && matches!(entry, Entry::Input(_))
                        && let Some(p) = self.pending.iter_mut().find(|p| !p.scheduled)
                    {
                        p.scheduled = true;
                        p.tick = self.scanned;
                    }
                }
            }
            self.scanned += 1;
        }
    }

    /// Acknowledges state chunks while downloading, and sends the server
    /// our progress and the inputs it doesn't have.
    fn flush(&mut self, now: Instant) {
        if !self.loaded && (self.got_chunks || self.last_ack.is_none_or(|t| now - t >= RESEND)) {
            self.got_chunks = false;
            self.last_ack = Some(now);
            let (capture, base) = match &self.download {
                Some(d) => (d.capture, d.base),
                None if self.downloaded.is_some() || self.capture != 0 => (self.capture, u32::MAX),
                None => (0, 0),
            };
            self.begin(SNAP_ACK);
            self.out.extend_from_slice(&capture.to_le_bytes());
            self.out.extend_from_slice(&base.to_le_bytes());
            let mut bits = [0u8; WINDOW / 8];
            if let Some(d) = &self.download {
                for (i, b) in bits.iter_mut().enumerate() {
                    for k in 0..8 {
                        if d.has(i * 8 + k) {
                            *b |= 1 << k;
                        }
                    }
                }
            }
            self.out.extend_from_slice(&bits);
            self.emit();
        }
        if !self.known {
            return;
        }
        if self.tick_ack_due {
            self.tick_ack_due = false;
            self.begin(PART_ACK);
            if let Some(parts) = &self.tick_parts {
                let epoch = u64::from(self.resync_number);
                write_part_ack(&mut self.out, self.connection, parts.tag, epoch, &parts.data);
                self.emit();
            }
        }
        let first = self.pending.iter().position(|p| p.id == u64::from(self.acked_seq));
        if let Some(at) = first.filter(|&at| self.pending[at].bytes.len() > MAX_INPUT_BYTES) {
            self.send_order_parts(at, now);
        }
        let fresh = self.have != self.sent_have || self.new_input || self.echo != 0;
        if !fresh && self.last_sent.is_some_and(|t| now - t < RESEND) {
            return;
        }
        let flags = if self.loaded { FLAG_LOADED } else { 0 } | if self.caught_up { FLAG_CAUGHT_UP } else { 0 };
        let have = self.have;
        let base = self.base;
        let echo = self.echo;
        let first_seq = self.acked_seq;
        let epoch = self.resync_number;
        self.begin(ORDERS);
        self.out.extend_from_slice(&have.to_le_bytes());
        self.out.extend_from_slice(&base.to_le_bytes());
        self.out.push(flags);
        self.out.extend_from_slice(&epoch.to_le_bytes());
        self.out.extend_from_slice(&echo.to_le_bytes());
        self.out.extend_from_slice(&first_seq.to_le_bytes());
        let count_at = self.out.len();
        self.out.push(0);
        let mut count = 0u8;
        let from = first.unwrap_or(self.pending.len());
        for p in &self.pending[from..] {
            if count == u8::MAX
                || p.bytes.len() > MAX_INPUT_BYTES
                || self.out.len() + ORDER_HEADER + p.bytes.len() > PACKET
            {
                break;
            }
            self.out.extend_from_slice(&p.tick.to_le_bytes());
            self.out.extend_from_slice(&(p.bytes.len() as u16).to_le_bytes());
            self.out.extend_from_slice(&p.bytes);
            count += 1;
        }
        self.out[count_at] = count;
        self.emit();
        self.sent_have = have;
        self.new_input = false;
        self.echo = 0;
        self.last_sent = Some(now);
    }

    fn send_order_parts(&mut self, at: usize, now: Instant) {
        let p = &self.pending[at];
        let (id, tick, len) = (p.id, p.tick, p.bytes.len());
        let sender = self.order_parts.get_or_insert_with(|| part_sender(id, len));
        sender.due(now, PART_WINDOW, CHUNK_RESEND, FLUSH_PACKETS, &mut self.due);
        for k in 0..self.due.len() {
            let index = self.due[k];
            if let Some(range) = part(len, index) {
                self.begin(ORDER_PART);
                write_part_id(&mut self.out, self.connection, id, tick);
                self.out.extend_from_slice(&(len as u32).to_le_bytes());
                self.out.extend_from_slice(&index.to_le_bytes());
                self.out.extend_from_slice(&self.pending[at].bytes[range]);
                self.emit();
            }
        }
    }

    /// Taking the server's state again after a desync.
    pub(super) fn resyncing(&self) -> bool {
        self.ever_loaded && !self.loaded
    }

    /// The server's player number, which a desync with it names.
    pub(super) fn server(&self) -> usize {
        self.server
    }

    fn has_room(&self, len: usize) -> bool {
        let large = large_bytes(self.pending.iter().map(|p| p.bytes.as_slice()));
        queue_room(self.pending.len(), large, len, self.input_limit)
    }

    /// Records an input set before a tick that runs now: it asks for the
    /// newest tick the server sent plus the delay.
    fn queue_input(&mut self, input: &[u8], tick: u64) {
        let mut bytes = self
            .spare_inputs
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(INPUT_ROOM));
        bytes.clear();
        bytes.extend_from_slice(input);
        let newest = self.have.saturating_sub(1).max(tick);
        let asked = (newest + u64::from(self.delay)).max(self.last_asked + 1);
        self.last_asked = asked;
        self.pending.push(PendingInput {
            id: u64::from(self.next_seq),
            tick: asked,
            scheduled: false,
            bytes,
        });
        self.next_seq = self.next_seq.wrapping_add(1);
        self.new_input = true;
    }
}

impl Lockstep {
    /// The largest input this peer can submit in bytes. In a server-ordered
    /// session this is the server's [`ServeOptions::max_input_bytes`], known
    /// once the server welcomes the client. Otherwise it is [`MAX_INPUT_BYTES`].
    #[must_use]
    pub fn input_limit(&self) -> usize {
        match &self.served {
            Some(Served::Server(s)) => s.options.max_input_bytes,
            Some(Served::Client(c)) => c.input_limit,
            None => MAX_INPUT_BYTES,
        }
    }

    /// Whether an input of `len` bytes would go out with the next tick, or
    /// wait for the inputs before it.
    pub(super) fn input_queue_has_room(&self, len: usize) -> bool {
        match &self.served {
            Some(Served::Server(s)) => s.options.dedicated || s.host_has_room(len),
            Some(Served::Client(c)) => c.has_room(len),
            None => true,
        }
    }

    /// Serves a **server-ordered** lockstep session on `addr` (UDP, such as
    /// `"0.0.0.0:7777"`; port 0 picks a free one): this peer decides which
    /// inputs go into each tick, runs on its own clock (the game's
    /// `fixed_hz`) and never waits for a
    /// client. Clients join with [`Lockstep::join`] as for any session (and
    /// rejoin with [`rejoin`](Self::rejoin)); they run each tick once the
    /// server's package for it arrived.
    ///
    /// For persistent games with many players, where one slow or late
    /// player must not hold the others up: up to [`MAX_SERVED_PLAYERS`]
    /// players, a dedicated server with no player of its own
    /// ([`ServeOptions::dedicated`]), late inputs moved to later ticks,
    /// clients that fall too far behind dropped ([`ServeOptions`]).
    /// [`timeout`](Self::timeout), [`checksum_every`](Self::checksum_every),
    /// [`join_state`](Self::join_state) and [`accept_web`](Self::accept_web)
    /// work as on [`host`](Self::host); the input delay is the server's
    /// choice per client.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::{Lockstep, ServeOptions};
    /// let server = Lockstep::serve("127.0.0.1:0", ServeOptions::default()).unwrap();
    /// assert!(server.local_addr().is_some());
    /// ```
    ///
    /// # Errors
    ///
    /// `Invalid` for options out of range ([`ServeOptions`] says
    /// which); the socket's error if `addr` can't be bound.
    pub fn serve(addr: impl ToSocketAddrs, options: ServeOptions) -> Result<Lockstep, Error> {
        if let Some(problem) = options.problem() {
            return Err(Error::new(ErrorKind::Invalid, problem));
        }
        let transport = Udp::bind(addr)?;
        Ok(Self::served_with(Box::new(transport), options))
    }

    /// A server-ordered session in memory: the server first, then
    /// `clients` clients that join it ([`Lockstep::join`]), over a link that
    /// loses and delays packets as `link` says (on the wall clock). For
    /// tests, and bots in one process: run each in its own game and
    /// thread. Clients beyond the server's slots are refused, and a client
    /// left unstarted can join or rejoin later.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::{LinkQuality, Lockstep, ServeOptions};
    /// let link = LinkQuality::new().delay_ms(20.0);
    /// let nets = Lockstep::serve_loopback(3, ServeOptions::default().with_dedicated(true), link);
    /// assert_eq!(nets.len(), 4);
    /// ```
    ///
    /// # Panics
    ///
    /// If `options` are out of range, or `clients` isn't 1 to 4096.
    #[must_use]
    pub fn serve_loopback(clients: usize, options: ServeOptions, link: LinkQuality) -> Vec<Lockstep> {
        if let Some(problem) = options.problem() {
            panic!("{problem}");
        }
        assert!(
            (1..=4096).contains(&clients),
            "Lockstep::serve_loopback: expected 1 to 4096 clients, got {clients}"
        );
        Local::network(clients + 1, 0, link)
            .into_iter()
            .enumerate()
            .map(|(i, transport)| {
                if i == 0 {
                    Self::served_with(Box::new(transport), options)
                } else {
                    Self::with(Session::new(Box::new(transport), Role::Client(Local::addr(0))), 0, 0)
                }
            })
            .collect()
    }

    pub(super) fn served_with(transport: Box<dyn Transport>, options: ServeOptions) -> Lockstep {
        let players = options.max_players;
        let mut net = Lockstep::default();
        let transport = super::lockstep::Slowed::over(transport);
        net.served = Some(Served::Server(Box::new(Server::new(transport, options))));
        net.player = if options.dedicated { players } else { 0 };
        net.players = players;
        net.current = vec![Vec::new(); players];
        net.changes = Vec::with_capacity(16);
        net.checksum_every = 60;
        net.state = LockstepState::Running;
        net
    }

    /// Whether this peer plays a slot of its own: false only on a dedicated
    /// server ([`ServeOptions::dedicated`]), whose [`player`](Self::player)
    /// is [`players`](Self::players), past every slot.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert!(ponko::net::Lockstep::default().has_player());
    /// ```
    #[must_use]
    pub fn has_player(&self) -> bool {
        !matches!(&self.served, Some(Served::Server(s)) if s.options.dedicated)
    }

    /// The input delay this peer's inputs are scheduled with, in ticks: the
    /// host's [`input_delay`](Self::input_delay) in a classic session; in a
    /// server-ordered one ([`Lockstep::serve`]) the server's latest choice for
    /// this client (0 on the server, whose own inputs go into the tick it
    /// builds next, and offline).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::Lockstep::default().current_input_delay(), 0);
    /// ```
    #[must_use]
    pub fn current_input_delay(&self) -> u32 {
        match &self.served {
            Some(Served::Client(c)) => c.delay,
            Some(Served::Server(_)) => 0,
            None => self.delay,
        }
    }

    /// Ticks this client has from the server and hasn't run yet (0 except
    /// on a client of a server-ordered session). The engine runs extra
    /// ticks per frame while it is over 1; a game may skip drawing while it
    /// is large.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::Lockstep::default().backlog(), 0);
    /// ```
    #[must_use]
    pub fn backlog(&self) -> u64 {
        self.served.as_ref().map_or(0, Served::backlog)
    }

    /// This client's inputs that went to the server and haven't run yet,
    /// oldest first, each with the tick it runs in ([`PendingInput`]): a
    /// game shows them at once (a building placed but not built yet). Empty
    /// except on a client of a server-ordered session.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # fn frame(ctx: &mut ponko::prelude::Ctx) {
    /// for pending in ctx.net.lockstep.pending_inputs() {
    ///     let _ = (pending.tick(), pending.scheduled(), pending.input::<u32>());
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn pending_inputs(&self) -> &[PendingInput] {
        match &self.served {
            Some(Served::Client(c)) => &c.pending,
            _ => &[],
        }
    }

    /// The players the server dropped in the current tick, with why (each
    /// also [`PlayerChange::Left`] in it). Only the server of a
    /// server-ordered session drops players this way; empty elsewhere.
    #[must_use]
    pub fn drops(&self) -> &[PlayerDrop] {
        match &self.served {
            Some(Served::Server(s)) => &s.drops,
            _ => &[],
        }
    }

    /// On the server of a server-ordered session: `player`'s round trip,
    /// input delay, how far behind it is and how many of its inputs came
    /// late. `None` for a slot without a client, and on other peers.
    #[must_use]
    pub fn player_link(&self, player: usize) -> Option<PlayerLink> {
        match &self.served {
            Some(Served::Server(s)) => s.player_link(player),
            _ => None,
        }
    }

    /// A classic client welcomed by a server-ordered host turns into its
    /// client, on the same transport.
    pub(super) fn become_served_client(&mut self, welcome: &[u8], now: Instant) {
        let mut r = Reader(welcome);
        // The header and the nonce, which the session checked.
        let _header = r.take(6 + 8);
        let (
            Some(player),
            Some(players),
            Some(server),
            Some(delay),
            Some(every),
            Some(token),
            Some(limit),
            Some(connection),
        ) = (r.u16(), r.u16(), r.u16(), r.u32(), r.u32(), r.u64(), r.u32(), r.u32())
        else {
            return;
        };
        let (player, players) = (usize::from(player), usize::from(players));
        let Some(host) = self.session.as_ref().and_then(|s| match s.role {
            Role::Client(host) => Some(host),
            Role::Host => None,
        }) else {
            return;
        };
        let limit = limit as usize;
        if player >= players
            || players > MAX_SERVED_PLAYERS
            || !(MAX_INPUT_BYTES..=MAX_SERVED_INPUT_BYTES).contains(&limit)
        {
            return;
        }
        let Some(mut session) = self.session.take() else { return };
        let transport = std::mem::replace(&mut session.transport, Box::new(super::lockstep::Gone));
        self.player = player;
        self.players = players;
        self.checksum_every = every;
        self.current = vec![Vec::new(); players];
        self.state = LockstepState::Connecting;
        let mut client = Client::new(transport, host, player, token, delay, now);
        client.players = players;
        client.input_limit = limit;
        client.connection = connection;
        client.nonce = session.nonce;
        client.stats = session.stats;
        client.server = usize::from(server);
        self.served = Some(Served::Client(Box::new(client)));
    }

    /// [`ready_at`](Self::ready_at) of a server-ordered session.
    pub(super) fn served_ready(&mut self, tick: u64, now: Instant) -> bool {
        if self.state == LockstepState::Lost {
            return false;
        }
        let Lockstep {
            served,
            current,
            changes,
            pending,
            checksum_every,
            timeout,
            log,
            arrival,
            join_stats,
            waits,
            start_over_for_joins,
            starting_over,
            ..
        } = self;
        let Some(served) = served.as_mut() else { return false };
        let result = match served {
            Served::Server(server) => {
                let ran = server.ready(
                    tick,
                    now,
                    ServerTurn {
                        start_over_for_joins: *start_over_for_joins,
                        starting_over,
                        current,
                        changes,
                        pending,
                        checksum_every: *checksum_every,
                        timeout: *timeout,
                    },
                    log,
                );
                if let Some((bytes, encode)) = server.finished_capture.take()
                    && let Some(stats) = join_stats.as_mut()
                {
                    stats.bytes = bytes;
                    stats.encode = encode;
                }
                Ok(ran)
            }
            Served::Client(client) => client_ready(
                client,
                tick,
                now,
                current,
                changes,
                pending,
                starting_over,
                *timeout,
                log,
                arrival,
                join_stats,
            ),
        };
        match result {
            Ok(true) => {
                log.tick_ran();
                *waits = 0;
                true
            }
            Ok(false) => false,
            Err(e) => self.lose(e),
        }
    }

    /// [`arrived`](Self::arrived) of a server-ordered client, once the
    /// loaded world matched the server's.
    pub(super) fn served_arrived(&mut self, arrival: &join::Arrival) {
        let Some(Served::Client(c)) = self.served.as_mut() else {
            return;
        };
        if c.ever_loaded {
            // A resync: in step again from the captured tick on.
            c.diverged = false;
            c.own_checks.clear();
            c.their_checks.clear();
            self.resynced += 1;
            self.log.first = None;
        }
        c.ever_loaded = true;
        c.loaded = true;
        let now = Instant::now();
        c.loaded_at = Some(now);
        c.last_heard = now;
        c.present = c.roster_at;
        if c.base != arrival.tick {
            // Never expected: the ticks kept are from the captured one on.
            c.clear_ticks();
            (c.base, c.have, c.scanned) = (arrival.tick, arrival.tick, arrival.tick);
        }
        self.state = LockstepState::Running;
    }

    /// [`end_tick`](Self::end_tick) of a server-ordered session.
    pub(super) fn served_end_tick(&mut self, world: &World, tick: u64) {
        let Lockstep {
            served,
            checksum_every,
            log,
            player,
            state_hash,
            sections,
            join_state,
            join_stats,
            resynced,
            linger,
            ..
        } = self;
        let Some(served) = served.as_mut() else { return };
        match served {
            Served::Server(server) => server.end_tick(
                world,
                tick,
                EndTurn {
                    checksum_every: *checksum_every,
                    log,
                    state_hash: state_hash.as_deref_mut(),
                    sections,
                    join_state: join_state.as_deref_mut(),
                    join_stats,
                    // Scripted sessions encode on their own clock.
                    inline: !*linger,
                },
            ),
            Served::Client(c) => {
                let every = *checksum_every;
                if every == 0 || !(tick + 1).is_multiple_of(u64::from(every)) {
                    return;
                }
                // Our resync count: the server ignores checks from before one.
                let check = Check::of(world, tick, *resynced, state_hash.as_deref_mut(), sections, log.dumps());
                c.begin(CHECK);
                check.write(&mut c.out);
                c.emit();
                if !c.diverged
                    && let Some(at) = c.their_checks.iter().position(|t| t.tick == check.tick)
                    && let Some(d) = check.compare(&c.their_checks[at], c.server)
                {
                    log.found(d, &check, &c.their_checks[at], *player);
                    c.diverged = true;
                }
                c.their_checks.retain(|t| t.tick > check.tick);
                c.own_checks.push_back(check);
                if c.own_checks.len() > 16 {
                    c.own_checks.pop_front();
                }
            }
        }
    }

    /// [`wait`](Self::wait) of a server-ordered session: a server sleeps
    /// until its next tick is due (polling every millisecond), a client
    /// yields, then sleeps a little.
    pub(super) fn served_wait(&mut self) -> bool {
        match self.served.as_ref() {
            Some(Served::Server(s)) => {
                let now = Instant::now();
                let next = s
                    .clock
                    .map(|(start, t0)| {
                        let since = s.built().saturating_sub(t0);
                        start + s.tick_len.saturating_mul(u32::try_from(since).unwrap_or(u32::MAX))
                    })
                    .unwrap_or(now);
                let wait = next.saturating_duration_since(now).min(Duration::from_millis(1));
                if wait.is_zero() {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(wait);
                }
            }
            _ => {
                self.waits += 1;
                if self.waits < 64 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        }
        self.state != LockstepState::Lost
    }

    /// The goodbye of a server-ordered session: a server keeps resending
    /// until every client has every tick (at most a second), then says
    /// goodbye; a client says goodbye.
    pub(super) fn served_drop(&mut self) {
        let timeout = self.timeout;
        let linger = self.linger;
        match self.served.as_mut() {
            Some(Served::Server(s)) => {
                #[cfg(not(target_arch = "wasm32"))]
                if linger {
                    let end = Instant::now() + super::lockstep::LINGER.min(timeout);
                    let mut desync = DesyncLog::default();
                    loop {
                        let now = Instant::now();
                        s.poll(now, 0, &mut desync);
                        s.flush(now);
                        s.transport.flush(now);
                        if now >= end || s.settled() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                #[cfg(target_arch = "wasm32")]
                let _ = (timeout, linger);
                for i in 0..s.remotes.len() {
                    let (addr, nonce) = (s.remotes[i].addr, s.remotes[i].nonce);
                    s.begin(BYE);
                    s.out.extend_from_slice(&nonce.to_le_bytes());
                    s.emit(addr);
                }
                s.transport.flush(Instant::now());
            }
            // Even when lost (a load that failed its check, say): the
            // server frees the slot at once.
            Some(Served::Client(c)) => {
                c.begin(BYE);
                c.out.extend_from_slice(&c.nonce.to_le_bytes());
                c.emit();
                c.transport.flush(Instant::now());
            }
            _ => {}
        }
    }
}

/// A server-ordered client's turn: true when tick `tick` runs now, an
/// error when the session is lost.
#[allow(clippy::too_many_arguments)]
fn client_ready(
    c: &mut Client,
    tick: u64,
    now: Instant,
    current: &mut [Vec<u8>],
    changes: &mut Vec<PlayerChange>,
    pending: &mut Vec<u8>,
    starting_over: &mut bool,
    timeout: Duration,
    log: &mut DesyncLog,
    arrival: &mut Option<join::Arrival>,
    join_stats: &mut Option<join::JoinStats>,
) -> Result<bool, String> {
    c.poll(now, log);
    if let Some(e) = c.error.take() {
        return Err(e);
    }
    if let Some((blob, at)) = c.downloaded.take() {
        let stats = join_stats.get_or_insert_with(Default::default);
        stats.tick = at;
        stats.bytes = blob.len() as u64;
        stats.download = now - c.welcomed;
        *arrival = Some(join::Arrival::open(blob, at)?);
    }
    if !c.loaded {
        if now - c.connecting_since > timeout {
            return Err(format!(
                "the server stopped sending the session's state for {timeout:?}"
            ));
        }
        c.flush(now);
        c.transport.flush(now);
        return Ok(false);
    }
    if now - c.last_heard > timeout {
        return Err(format!("the server stopped answering for {timeout:?}"));
    }
    if tick != c.base || c.have <= c.base {
        if c.host_left && c.have <= c.base {
            return Err("the server left the session".into());
        }
        c.flush(now);
        c.transport.flush(now);
        return Ok(false);
    }
    let Some(body) = c.ticks.pop_front().flatten() else {
        return Ok(false);
    };
    *starting_over = apply(
        &body,
        TickView {
            current,
            filled: &mut c.filled,
            present: &mut c.present,
            changes,
        },
    );
    if body.len() > TICK_BUDGET {
        c.large_bytes -= body.len();
    }
    recycle(&mut c.spare, body, TICK_BUDGET);
    c.base += 1;
    // Our own inputs that ran in it are done.
    while c.pending.first().is_some_and(|p| p.scheduled && p.tick <= tick) {
        let p = c.pending.remove(0);
        recycle(&mut c.spare_inputs, p.bytes, MAX_INPUT_BYTES);
    }
    // With the queue full the input waits for a later tick.
    if !pending.is_empty() && c.has_room(pending.len()) {
        c.queue_input(pending, tick);
        pending.clear();
    }
    if !c.caught_up && c.have - c.base <= u64::from(c.delay) + 2 {
        c.caught_up = true;
        if let Some(stats) = join_stats.as_mut()
            && let Some(at) = c.loaded_at
        {
            stats.catch_up = now - at;
            stats.catch_up_ticks = tick.saturating_sub(stats.tick);
        }
    }
    c.flush(now);
    c.transport.flush(now);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rosters_keep_a_bit_per_slot_and_travel() {
        let mut r = Roster::default();
        for p in [0, 7, 63, 64, 200, 255] {
            r.set(p, true);
        }
        r.set(7, false);
        r.set(MAX_SERVED_PLAYERS, true);
        let mut out = Vec::new();
        r.write(&mut out);
        assert_eq!(out.len(), ROSTER_BYTES);
        let back = Roster::read(&out);
        assert_eq!(back, r);
        assert!(back.get(0) && back.get(63) && back.get(64) && back.get(255));
        assert!(!back.get(7) && !back.get(1) && !back.get(MAX_SERVED_PLAYERS));
    }

    #[test]
    fn a_tick_body_gives_every_peer_the_same_inputs_and_changes() {
        let mut body = Vec::new();
        push_entry(&mut body, 3, LEFT);
        push_entry(&mut body, 70, JOINED);
        push_entry(&mut body, 5, 2);
        body.extend_from_slice(b"hi");
        let mut current = vec![Vec::new(); 80];
        current[9] = b"old".to_vec();
        let mut filled = vec![9];
        let mut present = Roster::default();
        present.set(3, true);
        let mut changes = Vec::new();
        apply(
            &body,
            TickView {
                current: &mut current,
                filled: &mut filled,
                present: &mut present,
                changes: &mut changes,
            },
        );
        assert_eq!(changes, [PlayerChange::Left(3), PlayerChange::Joined(70)]);
        assert!(!present.get(3) && present.get(70));
        assert_eq!(current[5], b"hi");
        assert!(current[9].is_empty(), "last tick's input is gone");
        assert_eq!(filled, [5]);
        // A body cut off ends at the last whole entry.
        let cut: Vec<_> = entries(&body[..body.len() - 1]).collect();
        assert_eq!(cut.len(), 2);
    }

    #[test]
    fn inputs_wait_for_their_tick_and_for_room_in_it() {
        let mut queue = VecDeque::new();
        queue.push_back(Queued {
            tick: 5,
            data: vec![1; 10],
        });
        queue.push_back(Queued {
            tick: 5,
            data: vec![2; 10],
        });
        let mut spare = Vec::new();
        let mut body = Vec::new();
        assert_eq!(
            take_input(&mut queue, 1, 4, &mut body, TICK_BUDGET, &mut spare),
            None,
            "not due yet"
        );
        assert_eq!(
            take_input(&mut queue, 1, 5, &mut body, TICK_BUDGET, &mut spare),
            Some((false, 10))
        );
        assert_eq!(body.len(), ENTRY + 10);
        // The next one is late by now; a full tick defers it again.
        let mut full = vec![0; TICK_BUDGET - ENTRY - 5];
        assert_eq!(
            take_input(&mut queue, 1, 6, &mut full, TICK_BUDGET, &mut spare),
            None,
            "no room"
        );
        assert_eq!(
            take_input(&mut queue, 1, 7, &mut body, TICK_BUDGET, &mut spare),
            Some((true, 10)),
            "late"
        );
        assert!(queue.is_empty());
        assert_eq!(spare.len(), 2, "buffers are kept for reuse");
    }

    #[test]
    fn options_out_of_range_are_refused_with_the_reason() {
        let bad = |o: ServeOptions| Lockstep::serve("127.0.0.1:0", o).unwrap_err().to_string();
        assert!(bad(ServeOptions::new().with_max_players(1)).contains("2 to 256"));
        assert!(bad(ServeOptions::new().with_max_players(300)).contains("got 300"));
        assert!(bad(ServeOptions::new().with_input_delay(5, 2)).contains("min <= max"));
        assert!(bad(ServeOptions::new().with_max_behind(0)).contains("max_behind"));
        assert!(bad(ServeOptions::new().with_max_input_bytes(MAX_SERVED_INPUT_BYTES + 1)).contains("max_input_bytes"));
        assert!(bad(ServeOptions::new().with_max_input_bytes(MAX_INPUT_BYTES - 1)).contains("max_input_bytes"));
        assert!(
            Lockstep::serve(
                "127.0.0.1:0",
                ServeOptions::new().with_max_players(1).with_dedicated(true)
            )
            .is_ok()
        );
    }

    fn part_packet(kind: u8, connection: u32, id: u64, tag: u64, total: usize, index: u32) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend([VERSION, kind]);
        write_part_id(&mut bytes, connection, id, tag);
        bytes.extend_from_slice(&(total as u32).to_le_bytes());
        bytes.extend_from_slice(&index.to_le_bytes());
        if let Some(range) = part(total, index) {
            bytes.resize(bytes.len() + range.len(), 7);
        }
        bytes
    }

    #[test]
    fn the_server_bounds_reassembly_and_rejects_an_over_limit_sender() {
        use super::super::scripted::{Shared, addr, port};
        let network: Shared = Default::default();
        let limit = 8 * 1024;
        let mut server = Server::new(port(&network, 0), ServeOptions::default().with_max_input_bytes(limit));
        let now = server.epoch;
        let mut log = DesyncLog::default();
        let mut r = Remote::new(addr(1), 1, 3, now);
        r.member = true;
        r.connection = 9;
        server.remotes.push(r);

        for (from, connection, seq, index) in [
            (addr(2), 9, 0, 0),
            (addr(1), 8, 0, 0),
            (addr(1), 9, 1, 0),
            (addr(1), 9, 0, u32::MAX),
        ] {
            server.receive(
                from,
                &part_packet(ORDER_PART, connection, seq, 2, limit, index),
                now,
                0,
                &mut log,
            );
            assert!(server.remotes[0].order_parts.is_none());
        }
        let first = part_packet(ORDER_PART, 9, 0, 2, limit, 0);
        for _ in 0..5 {
            server.receive(addr(1), &first, now, 0, &mut log);
        }
        let remote = &server.remotes[0];
        assert_eq!(remote.order_parts.as_ref().unwrap().data.total(), limit);
        assert!(remote.inputs.is_empty());
        assert_eq!(remote.next_seq, 0);

        let too_large = part_packet(ORDER_PART, 9, 0, 2, limit + 1, 0);
        server.receive(addr(1), &too_large, now, 0, &mut log);
        assert!(server.remotes.is_empty());
        assert_eq!(
            server.dropping[0].reason,
            DropReason::InputTooLarge {
                bytes: limit + 1,
                limit
            }
        );
        let rejection = network.lock().unwrap().log.last().unwrap().bytes.clone();
        let mut c = Client::new(port(&network, 1), addr(0), 1, 7, 3, now);
        c.receive(addr(0), &rejection, now, &mut log);
        assert!(c.error.unwrap().contains("8193 bytes (the limit is 8192)"));

        let mut r = Remote::new(addr(1), 1, 3, now);
        r.member = true;
        r.connection = 10;
        server.remotes.push(r);
        server.receive(addr(1), &first, now, 0, &mut log);
        assert!(
            server.remotes[0].order_parts.is_none(),
            "the old connection cannot seed a rejoin"
        );
    }

    #[test]
    fn ticks_after_a_large_one_go_out_beside_its_parts() {
        use super::super::scripted::{Shared, addr, port};
        let network: Shared = Default::default();
        let options = ServeOptions::default().with_dedicated(true).with_max_players(3);
        let mut s = Server::new(port(&network, 0), options);
        let now = s.epoch;
        let mut r = Remote::new(addr(1), 1, 3, now);
        r.member = true;
        s.remotes.push(r);
        s.build(0);
        s.remotes[0].queue(1, vec![7; 4000], 0);
        s.build(1);
        s.build(2);
        s.flush(now);
        let log = &network.lock().unwrap().log;
        let u64_at = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        // (first tick, count) of every TICKS packet, and the tick of every part.
        let ticks: Vec<_> = log
            .iter()
            .filter(|d| d.bytes[5] == TICKS)
            .map(|d| (u64_at(&d.bytes, 15), u64::from(d.bytes[23])))
            .collect();
        let parts: Vec<_> = log
            .iter()
            .filter(|d| d.bytes[5] == TICK_PART)
            .map(|d| u64_at(&d.bytes, 10))
            .collect();
        assert!(ticks.iter().any(|&(first, n)| first <= 2 && 2 < first + n), "{ticks:?}");
        assert!(
            ticks.iter().all(|&(first, n)| !(first <= 1 && 1 < first + n)),
            "{ticks:?}"
        );
        assert_eq!(parts, vec![1; 4000_usize.div_ceil(PART_CHUNK)]);
    }

    #[test]
    fn a_client_ignores_unknown_and_finished_tick_fragments_and_bounds_the_next_tick() {
        let now = Instant::now();
        let host = SocketAddr::from(([127, 0, 0, 1], 1));
        let mut c = Client::new(Box::new(super::super::lockstep::Gone), host, 1, 5, 3, now);
        c.connection = 9;
        c.base = 21;
        c.have = 21;
        let too_large = served_tick_limit(c.input_limit) + 1;
        let next = part_packet(TICK_PART, 9, 21, 0, too_large, 0);
        let mut log = DesyncLog::default();
        c.receive(host, &next, now, &mut log);
        assert!(c.error.is_none(), "no capture announced yet");
        c.known = true;
        // A tick it ran, one too far ahead, another resync's, another connection's.
        for (connection, id, epoch) in [(9, 20, 0), (9, 21 + MAX_KEPT, 0), (9, 21, 1), (8, 21, 0)] {
            c.receive(
                host,
                &part_packet(TICK_PART, connection, id, epoch, too_large, 0),
                now,
                &mut log,
            );
            assert!(c.error.is_none());
            assert!(c.tick_parts.is_none());
        }
        c.receive(host, &next, now, &mut log);
        assert!(c.error.unwrap().contains("the limit is"));
        assert!(c.tick_parts.is_none());
    }

    #[test]
    fn a_large_input_leaves_room_for_other_players_small_inputs() {
        let options = ServeOptions::default().with_max_players(3);
        let mut s = Server::new(Box::new(super::super::lockstep::Gone), options);
        let mut remote = Remote::new(SocketAddr::from(([127, 0, 0, 1], 1)), 1, 3, s.epoch);
        remote.member = true;
        s.remotes.push(remote);
        for _ in 0..3 {
            s.host.push_back(Queued {
                tick: 0,
                data: vec![1; options.max_input_bytes],
            });
        }
        let mut sizes = Vec::new();
        for tick in 0..5 {
            s.remotes[0].queue(tick, vec![2; MAX_INPUT_BYTES], tick);
            s.build(tick);
            let body = s.ticks.back().unwrap();
            assert!(valid_body(body, options.max_players, options.max_input_bytes));
            assert!(entries(body).any(|(p, e)| p == 1 && matches!(e, Entry::Input(i) if i.len() == MAX_INPUT_BYTES)));
            sizes.push(body.len() > TICK_BUDGET);
            if tick == 2 {
                // The client got the large tick 0 only now.
                s.remotes[0].acked = 1;
            }
        }
        // The second large tick waits until the client has the first; the
        // other player's input goes in every tick meanwhile.
        assert_eq!(sizes, [true, false, false, true, false]);
    }

    #[test]
    fn a_dropped_client_says_why_and_how_to_come_back() {
        let host = SocketAddr::from(([127, 0, 0, 1], 1));
        let mut c = Client::new(Box::new(super::super::lockstep::Gone), host, 2, 77, 3, Instant::now());
        let mut packet = Vec::new();
        packet.extend_from_slice(&MAGIC);
        packet.extend([VERSION, REJECT]);
        packet.extend_from_slice(&c.nonce.to_le_bytes());
        packet.push(DROPPED_BEHIND);
        packet.extend_from_slice(&45u64.to_le_bytes());
        packet.extend_from_slice(&30u64.to_le_bytes());
        let mut desync = DesyncLog::default();
        // Another sender's refusal changes nothing.
        c.receive(
            SocketAddr::from(([127, 0, 0, 1], 9)),
            &packet,
            Instant::now(),
            &mut desync,
        );
        assert!(c.error.is_none());
        c.receive(host, &packet, Instant::now(), &mut desync);
        let error = c.error.take().unwrap();
        assert!(error.contains("fell 45 ticks behind (the limit is 30)"), "{error}");
        assert!(error.contains("Lockstep::rejoin"), "{error}");
        assert_eq!(
            Served::Client(Box::new(c)).token(),
            Some(77),
            "the token stays for the rejoin"
        );
    }

    #[test]
    fn each_input_asks_for_a_later_tick_than_the_one_before() {
        let host = SocketAddr::from(([127, 0, 0, 1], 1));
        let mut c = Client::new(Box::new(super::super::lockstep::Gone), host, 1, 5, 3, Instant::now());
        c.have = 11;
        // Two inputs given while no new tick came (a catch-up burst): the
        // second asks for the next tick, not to share the first one's.
        c.queue_input(b"a", 8);
        c.queue_input(b"b", 9);
        let asked: Vec<u64> = c.pending.iter().map(|p| p.tick).collect();
        assert_eq!(asked, [13, 14]);
        // Further ahead again once ticks arrive: the delay counts from the
        // newest.
        c.have = 20;
        c.queue_input(b"c", 10);
        assert_eq!(c.pending[2].tick, 22);
    }

    #[test]
    fn the_delay_follows_the_round_trip_and_late_inputs() {
        let options = ServeOptions::default();
        let tick = Duration::from_secs_f64(1.0 / 60.0);
        let addr = SocketAddr::from(([127, 0, 0, 1], 9));
        let mut r = Remote::new(addr, 1, 3, Instant::now());
        assert_eq!(r.needed_delay(tick, &options), 3, "unmeasured: as it was");
        r.srtt = Some(0.0);
        assert_eq!(r.needed_delay(tick, &options), 1, "no latency: the next tick");
        r.srtt = Some(0.1);
        r.rttvar = 0.0;
        assert_eq!(r.needed_delay(tick, &options), 7, "100 ms at 60 Hz: 6 ticks, and one");
        r.delay = 7;
        r.late_window = 2;
        assert_eq!(r.needed_delay(tick, &options), 8, "late inputs: one more");
        r.srtt = Some(10.0);
        assert_eq!(r.needed_delay(tick, &options), 32, "never past the maximum");
    }
}
