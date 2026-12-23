//! Joining a running lockstep session ([`Lockstep`](super::Lockstep)): the state a
//! joiner loads, how the host captures it and how it travels.
//!
//! The host captures the simulation at a tick boundary `C` (the state
//! before tick `C` runs) into one blob, sends it in chunks while the
//! session goes on, and keeps every input from `C` for the joiner; the
//! joiner loads the blob, runs the ticks since `C` from those inputs and
//! takes part from a tick the host picks. `book/src/lockstep.md`,
//! "Joining a running session", has the whole protocol.
//!
//! # The blob
//!
//! | Bytes | What |
//! |---|---|
//! | 4 | `PKJN` |
//! | 1 | layout version (2) |
//! | 1 | kind: 0 the engine's world, 1 a [`JoinState`] of the game's |
//! | 1 | the players present at tick `C - 1` (bit per slot) |
//! | 8 | `C` |
//! | 8 | checksum of everything after it |
//! | ... | the hash at `C` ([`WorldHashParts`], with the game's [`StateHash`](super::StateHash) sections first): total, part count, then name length, name, hash per part |
//! | 8 | the world's own hash at `C`, without the game's sections |
//! | ... | the payload |
//!
//! The engine's world as payload: the length of the world save, the save
//! in [`SaveFormat::Binary`](crate::reflect::SaveFormat::Binary), then the
//! world's arrangement ([`World::save_arrangement`]) LZ4-compressed after
//! its length. A game's [`JoinState`]: its bytes.

use std::time::Duration;

use ponko_ecs::World;

use crate::error::Error;
use crate::jobs::Job;
use crate::perf::Instant;
use crate::reflect::{SaveFormat, WorldCapture, WorldHashParts};

/// A simulation's state for players who join a running lockstep session,
/// for a game whose simulation isn't (only) in the ECS world: give it with
/// [`Lockstep::join_state`](super::Lockstep::join_state) on every peer.
///
/// Without one, the engine sends its own: the world's reflected components
/// and resources ([`WorldReflect::save`](crate::reflect::WorldReflect::save)) and its arrangement (the order
/// queries visit entities in and the ids the next spawns get,
/// [`World::save_arrangement`]).
///
/// ```
/// use ponko::net::{JoinState, Lockstep};
/// use ponko::prelude::*;
///
/// /// A simulation kept outside the ECS, behind a shared handle.
/// struct Board(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
///
/// impl JoinState for Board {
///     fn capture(&mut self, _world: &World, out: &mut Vec<u8>) {
///         out.extend_from_slice(&self.0.lock().unwrap());
///     }
///     fn restore(&mut self, _world: &mut World, bytes: &[u8]) -> Result<(), Error> {
///         *self.0.lock().unwrap() = bytes.to_vec();
///         Ok(())
///     }
/// }
///
/// let board = std::sync::Arc::new(std::sync::Mutex::new(vec![0u8; 64]));
/// let net = Lockstep::host("127.0.0.1:0", 4).unwrap().join_state(Board(board.clone()));
/// # let _ = net;
/// ```
pub trait JoinState: Send + 'static {
    /// On the host, at the end of a tick: appends everything a joiner needs
    /// to go on from the next tick to `out`. Runs on the game thread, which
    /// the other players wait for, so keep it to a copy.
    fn capture(&mut self, world: &World, out: &mut Vec<u8>);

    /// On the joiner, before its first tick: replaces the simulation's
    /// state with what [`capture`](Self::capture) wrote. An error fails the
    /// join with it.
    ///
    /// # Errors
    ///
    /// Whatever the game finds wrong with `bytes`.
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), Error>;
}

/// How a join went, on the joiner and on the host that captured the state
/// ([`Lockstep::join_stats`](super::Lockstep::join_stats)). Times this peer didn't
/// measure are zero.
///
/// ```
/// assert!(ponko::net::Lockstep::default().join_stats().is_none());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinStats {
    /// The tick the state was captured before.
    pub tick: u64,
    /// Bytes of the captured state, as sent.
    pub bytes: u64,
    /// Host: how long capturing held up the game thread (and so every
    /// other player).
    pub capture: Duration,
    /// Host: encoding the capture on a background thread.
    pub encode: Duration,
    /// Joiner: from the welcome to the last byte of the state.
    pub download: Duration,
    /// Joiner: loading the state into the world.
    pub load: Duration,
    /// Joiner: from the load until it had run every tick the others had.
    pub catch_up: Duration,
    /// Joiner: ticks it ran to catch up.
    pub catch_up_ticks: u64,
}

const MAGIC: &[u8; 4] = b"PKJN";
const LAYOUT: u8 = 2;
const KIND_WORLD: u8 = 0;
const KIND_GAME: u8 = 1;
/// No state: why the host couldn't save its world, as text.
const KIND_REFUSED: u8 = 2;
/// The largest state a joiner accepts, and the largest part of it.
pub(super) const MAX_STATE: u64 = 1 << 30;

/// A 64-bit checksum of `bytes`, a word at a time (FNV-1a's prime on
/// 8-byte words, finished with a SplitMix step): finds damage, not attacks.
pub(super) fn checksum(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ bytes.len() as u64;
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        h = (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x0000_0100_0000_01b3);
        h ^= h >> 29;
    }
    let mut last = [0u8; 8];
    last[..rest.len()].copy_from_slice(rest);
    h = (h ^ u64::from_le_bytes(last)).wrapping_mul(0x0000_0100_0000_01b3);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// Where a capture's encoding runs.
enum Encoding {
    /// On a job: the game thread only copies.
    Job(Job<Vec<u8>>),
    /// Done on the game thread (scripted tests, whose steps must not
    /// depend on when a thread finishes).
    Done(Option<Vec<u8>>),
}

/// A capture of the host's simulation before tick `tick`, being encoded.
pub(super) struct Capture {
    pub(super) id: u32,
    pub(super) tick: u64,
    job: Encoding,
    /// Game-thread time.
    pub(super) capture: Duration,
    started: Instant,
}

impl Capture {
    /// Captures `world` (or the game's state, with `game`) before tick
    /// `tick`, with `present` the players present in the tick before and
    /// `sections` the game's own hashed sections at that tick (the world's
    /// hash is worked out here: from the copy, on the job; none with
    /// `game_only`, [`Lockstep::game_state_only`](super::Lockstep::game_state_only)).
    /// Only the copy happens here; the encoding runs on a job, unless
    /// `inline`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn take(
        id: u32,
        world: &World,
        tick: u64,
        present: u8,
        game: Option<&mut dyn JoinState>,
        inline: bool,
        sections: Vec<(&'static str, u64)>,
        game_only: bool,
    ) -> Capture {
        let started = Instant::now();
        let spawn = |work: Box<dyn FnOnce() -> Vec<u8> + Send>| {
            if inline {
                Encoding::Done(Some(work()))
            } else {
                Encoding::Job(Job::spawn(work))
            }
        };
        let job = match game {
            Some(game) => {
                // The game writes its state straight after the blob's
                // header: one copy of it, sealed on the job.
                let world_parts = super::desync::world_parts(world, game_only);
                let (ecs, hash) = super::desync::with_sections(world_parts, &sections);
                let mut out = header(KIND_GAME, present, tick, (ecs, &hash));
                game.capture(world, &mut out);
                spawn(Box::new(move || seal(out)))
            }
            None => {
                // Only a copy here; the hash, the save and the arrangement
                // are made from it on the job (`WorldCapture`).
                let mut capture = WorldCapture::new();
                capture.capture(world);
                spawn(Box::new(move || {
                    let (ecs, hash) = super::desync::with_sections(capture.hash_parts(), &sections);
                    let save = match capture.save() {
                        Ok(save) => save,
                        // The joiner gets the reason instead of a world
                        // that lacks something.
                        Err(e) => {
                            eprintln!("ponko lockstep: a player can't join: {e}");
                            let mut out = header(KIND_REFUSED, present, tick, (ecs, &hash));
                            out.extend_from_slice(e.to_string().as_bytes());
                            return seal(out);
                        }
                    };
                    let mut arrangement = Vec::new();
                    capture.save_arrangement(&mut arrangement);
                    drop(capture);
                    let save = SaveFormat::Binary.encode(&save);
                    let arrangement = lz4_flex::compress_prepend_size(&arrangement);
                    let mut out = header(KIND_WORLD, present, tick, (ecs, &hash));
                    out.reserve(8 + save.len() + arrangement.len());
                    out.extend_from_slice(&(save.len() as u64).to_le_bytes());
                    out.extend_from_slice(&save);
                    out.extend_from_slice(&arrangement);
                    seal(out)
                }))
            }
        };
        Capture {
            id,
            tick,
            job,
            capture: started.elapsed(),
            started,
        }
    }

    /// The encoded blob once the job is done, and how long encoding took.
    pub(super) fn poll(&mut self) -> Option<(Vec<u8>, Duration)> {
        let encode = self.started.elapsed().saturating_sub(self.capture);
        match &mut self.job {
            Encoding::Job(job) => job.is_done().then(|| job.take()).flatten().map(|b| (b, encode)),
            Encoding::Done(bytes) => bytes.take().map(|b| (b, encode)),
        }
    }
}

/// Where the checksum is in a blob, and where what it covers starts.
const SUM_AT: usize = 4 + 3 + 8;
const BODY_AT: usize = SUM_AT + 8;

/// A blob's header up to the payload, with room for the checksum
/// ([`seal`] writes it once the payload follows).
fn header(kind: u8, present: u8, tick: u64, (ecs, hash): (u64, &WorldHashParts)) -> Vec<u8> {
    let mut out = Vec::with_capacity(BODY_AT + 18 + hash.parts.len() * 24);
    out.extend_from_slice(MAGIC);
    out.extend([LAYOUT, kind, present]);
    out.extend_from_slice(&tick.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&hash.total.to_le_bytes());
    out.extend_from_slice(&(hash.parts.len().min(u16::MAX as usize) as u16).to_le_bytes());
    for (name, h) in hash.parts.iter().take(u16::MAX as usize) {
        let name = &name.as_bytes()[..name.len().min(255)];
        out.push(name.len() as u8);
        out.extend_from_slice(name);
        out.extend_from_slice(&h.to_le_bytes());
    }
    out.extend_from_slice(&ecs.to_le_bytes());
    out
}

/// Writes the checksum of everything after it into a blob.
fn seal(mut out: Vec<u8>) -> Vec<u8> {
    let sum = checksum(&out[BODY_AT..]);
    out[SUM_AT..BODY_AT].copy_from_slice(&sum.to_le_bytes());
    out
}

#[cfg(test)]
fn blob(kind: u8, present: u8, tick: u64, hash: (u64, &WorldHashParts), payload: &[u8]) -> Vec<u8> {
    let mut out = header(kind, present, tick, hash);
    out.extend_from_slice(payload);
    seal(out)
}

/// A blob opened by the joiner.
pub(crate) struct Arrival {
    /// The state is from before this tick.
    pub(crate) tick: u64,
    /// The players present in the tick before.
    pub(super) present: u8,
    pub(super) hash: WorldHashParts,
    /// The world's own hash, without the game's sections.
    pub(super) world: u64,
    pub(crate) payload: Payload,
}

/// What a joiner loads.
pub(crate) enum Payload {
    /// The engine's world: a world save, and the world's arrangement.
    World { save: Vec<u8>, arrangement: Vec<u8> },
    /// A [`JoinState`]'s bytes.
    Game(Vec<u8>),
}

impl Arrival {
    /// Opens a blob, checking everything a damaged one could get wrong. A
    /// game's own state stays in the blob's memory (no second copy).
    pub(super) fn open(mut blob: Vec<u8>, tick: u64) -> Result<Arrival, String> {
        let damaged = |what: &str| format!("the state from the host arrived damaged ({what}); join again");
        let mut r = super::Reader(&blob);
        if r.take(4) != Some(&MAGIC[..]) || r.u8() != Some(LAYOUT) {
            return Err(damaged("not a lockstep state of this version"));
        }
        let (Some(kind), Some(present), Some(at), Some(sum)) = (r.u8(), r.u8(), r.u64(), r.u64()) else {
            return Err(damaged("cut off"));
        };
        if checksum(r.0) != sum {
            return Err(damaged("checksum mismatch"));
        }
        if at != tick {
            return Err(damaged("another tick than announced"));
        }
        let hash = (|| {
            let total = r.u64()?;
            let n = r.u16()?;
            let mut parts = Vec::with_capacity(usize::from(n));
            for _ in 0..n {
                let len = r.u8()?;
                let name = String::from_utf8_lossy(r.take(usize::from(len))?).into_owned();
                parts.push((name, r.u64()?));
            }
            Some(WorldHashParts { total, parts })
        })()
        .ok_or_else(|| damaged("cut off"))?;
        let world = r.u64().ok_or_else(|| damaged("cut off"))?;
        let payload = match kind {
            KIND_GAME => {
                let at = blob.len() - r.0.len();
                blob.drain(..at);
                Payload::Game(blob)
            }
            KIND_WORLD => {
                let len = r.u64().filter(|&n| n <= MAX_STATE).ok_or_else(|| damaged("cut off"))?;
                let save = r.take(len as usize).ok_or_else(|| damaged("cut off"))?.to_vec();
                // The arrangement's size comes first: bounded before LZ4 allocates it.
                let size = r.0.first_chunk::<4>().map(|b| u32::from_le_bytes(*b));
                if size.is_none_or(|n| u64::from(n) > MAX_STATE) {
                    return Err(damaged("cut off"));
                }
                let arrangement = lz4_flex::decompress_size_prepended(r.0).map_err(|_| damaged("arrangement"))?;
                Payload::World { save, arrangement }
            }
            KIND_REFUSED => {
                let why = String::from_utf8_lossy(r.0);
                return Err(format!("the host can't send its world: {why}"));
            }
            _ => return Err(damaged("an unknown kind of state")),
        };
        Ok(Arrival {
            tick,
            present,
            hash,
            world,
            payload,
        })
    }
}

/// Loads `arrival` into the game: the engine's world as a scene load
/// replaces it (its table in `Ctx::load_scene` says what is replaced and
/// what is kept), then arranged as the host's; or the game's own state
/// through its `JoinState`.
pub(crate) fn load(
    ctx: &mut crate::ctx::Ctx,
    arrival: &Arrival,
    game: Option<&mut dyn JoinState>,
) -> Result<(), String> {
    match (&arrival.payload, game) {
        (Payload::Game(bytes), Some(game)) => Ok(game.restore(&mut ctx.world, bytes)?),
        (Payload::Game(_), None) => Err("the host sent a game's own state (Lockstep::join_state), \
                                         but this peer has no JoinState: give every peer the same one"
            .into()),
        (Payload::World { .. }, Some(_)) => Err("the host sent the engine's world, but this peer has a \
                                                 JoinState (Lockstep::join_state): give every peer the same one"
            .into()),
        (Payload::World { save, arrangement }, None) => {
            let save = SaveFormat::decode(save).map_err(|e| format!("the host's world save doesn't load: {e}"))?;
            ctx.replace_world_now(&save).map_err(|e| e.to_string())?;
            let arranged = ctx
                .world
                .restore_arrangement(arrangement)
                .map_err(|e| format!("the loaded world can't take the host's arrangement: {e}"));
            // Commands recorded before the arrangement can't spawn after it.
            ctx.commands = ctx.world.commands();
            arranged
        }
    }
}

/// [`load`] without a game around the world: for the conformance tests,
/// whose peers are a bare `World` each.
#[cfg(test)]
pub(super) fn load_world(world: &mut World, arrival: &Arrival, game: Option<&mut dyn JoinState>) -> Result<(), String> {
    match (&arrival.payload, game) {
        (Payload::Game(bytes), Some(game)) => Ok(game.restore(world, bytes)?),
        (Payload::World { save, arrangement }, None) => {
            use crate::reflect::WorldReflect;
            let save = SaveFormat::decode(save).map_err(|e| e.to_string())?;
            world.load(&save).map_err(|e| e.to_string())?;
            world.restore_arrangement(arrangement).map_err(|e| e.to_string())
        }
        _ => Err("another kind of state than this peer takes".into()),
    }
}

/// The joiner's side of a transfer: chunks in, in any order.
pub(super) struct Download {
    pub(super) capture: u32,
    pub(super) tick: u64,
    buf: Vec<u8>,
    got: Vec<bool>,
    missing: usize,
    /// The first chunk not received yet.
    pub(super) base: u32,
}

impl Download {
    /// A download of `total` bytes in chunks of `chunk`, or `None` if it is
    /// too large to accept.
    pub(super) fn new(capture: u32, tick: u64, total: u64, chunk: usize) -> Option<Download> {
        if total == 0 || total > MAX_STATE {
            return None;
        }
        let count = (total as usize).div_ceil(chunk);
        Some(Download {
            capture,
            tick,
            buf: vec![0; total as usize],
            got: vec![false; count],
            missing: count,
            base: 0,
        })
    }

    /// Takes chunk `index`; false if it doesn't fit.
    pub(super) fn put(&mut self, index: u32, data: &[u8], chunk: usize) -> bool {
        let i = index as usize;
        let at = i * chunk;
        let fits = i < self.got.len()
            && at + data.len() <= self.buf.len()
            && (data.len() == chunk || at + data.len() == self.buf.len());
        if !fits {
            return false;
        }
        if !self.got[i] {
            self.got[i] = true;
            self.missing -= 1;
            self.buf[at..at + data.len()].copy_from_slice(data);
            while self.got.get(self.base as usize) == Some(&true) {
                self.base += 1;
            }
        }
        true
    }

    pub(super) fn done(&self) -> bool {
        self.missing == 0
    }

    pub(super) fn total(&self) -> usize {
        self.buf.len()
    }

    pub(super) fn received(&self) -> usize {
        (self.got.len() - self.missing) * (self.buf.len() / self.got.len().max(1))
    }

    /// Whether chunk `base + i` is in, for the acknowledgement bitmap.
    pub(super) fn has(&self, i: usize) -> bool {
        self.got.get(self.base as usize + i) == Some(&true)
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

/// Chunks a transfer keeps track of at once: those in flight from the first
/// unacknowledged one, so its bookkeeping stays this size for any state.
const SPAN: usize = super::WINDOW;

/// The host's side of a transfer to one joiner.
pub(super) struct Transfer {
    pub(super) capture: u32,
    pub(super) tick: u64,
    /// The blob, once encoded.
    pub(super) bytes: Option<std::sync::Arc<Vec<u8>>>,
    /// Chunks in the blob.
    count: u32,
    /// Chunk `i` in `base..base + SPAN` is acknowledged: bit `i % SPAN`.
    acked: [u64; SPAN / 64],
    /// When chunk `i` in `base..base + SPAN` was sent last: slot `i % SPAN`.
    sent_at: [Option<Instant>; SPAN],
    /// The first chunk not acknowledged.
    pub(super) base: u32,
}

impl Transfer {
    pub(super) fn new(capture: u32, tick: u64) -> Transfer {
        Transfer {
            capture,
            tick,
            bytes: None,
            count: 0,
            acked: [0; SPAN / 64],
            sent_at: [None; SPAN],
            base: 0,
        }
    }

    pub(super) fn ready(&mut self, bytes: std::sync::Arc<Vec<u8>>, chunk: usize) {
        self.set_len(bytes.len(), chunk);
        self.bytes = Some(bytes);
    }

    /// Starts tracking chunks whose bytes are owned by the caller.
    pub(super) fn set_len(&mut self, len: usize, chunk: usize) {
        self.count = u32::try_from(len.div_ceil(chunk)).unwrap_or(u32::MAX);
    }

    /// Every chunk is acknowledged.
    pub(super) fn done(&self) -> bool {
        self.bytes.is_some() && self.base == self.count
    }

    /// The end of the chunks tracked now.
    fn end(&self) -> u32 {
        self.base.saturating_add(SPAN as u32).min(self.count)
    }

    fn is_acked(&self, i: u32) -> bool {
        let slot = i as usize % SPAN;
        self.acked[slot / 64] >> (slot % 64) & 1 != 0
    }

    /// Marks chunk `i` (tracked) acknowledged; whether it wasn't yet.
    fn mark(&mut self, i: u32) -> bool {
        let slot = i as usize % SPAN;
        let fresh = self.acked[slot / 64] >> (slot % 64) & 1 == 0;
        self.acked[slot / 64] |= 1 << (slot % 64);
        fresh
    }

    /// The joiner has every chunk before `base`, and those whose bit is set
    /// in `bits` after it. Returns how many chunks that acknowledged anew.
    /// Only chunks in flight count: the joiner can't have others.
    pub(super) fn ack(&mut self, base: u32, bits: &[u8]) -> u32 {
        let end = self.end();
        let mut fresh = 0;
        for i in self.base..base.min(end) {
            fresh += u32::from(self.mark(i));
        }
        for k in 0..bits.len() * 8 {
            let Some(i) = u32::try_from(k).ok().and_then(|k| base.checked_add(k)) else {
                break;
            };
            if i >= end {
                break;
            }
            if i >= self.base && bits[k / 8] >> (k % 8) & 1 != 0 {
                fresh += u32::from(self.mark(i));
            }
        }
        // Chunks passed free their slots for the ones entering the window.
        while self.base < self.count && self.is_acked(self.base) {
            let slot = self.base as usize % SPAN;
            self.acked[slot / 64] &= !(1 << (slot % 64));
            self.sent_at[slot] = None;
            self.base += 1;
        }
        fresh
    }

    /// The chunks to send now, at most `max`: in the `window` (at most the
    /// span) from the first unacknowledged one, those never sent or sent
    /// `resend` ago. Marks them sent and returns how many were sent before
    /// (lost, or slow).
    pub(super) fn due(
        &mut self,
        now: Instant,
        window: usize,
        resend: Duration,
        max: usize,
        out: &mut Vec<u32>,
    ) -> usize {
        out.clear();
        let mut again = 0;
        let end = self.base.saturating_add(window.min(SPAN) as u32).min(self.count);
        for i in self.base..end {
            if out.len() >= max {
                break;
            }
            let slot = i as usize % SPAN;
            if self.is_acked(i) {
                continue;
            }
            match self.sent_at[slot] {
                Some(t) if now - t < resend => continue,
                Some(_) => again += 1,
                None => {}
            }
            self.sent_at[slot] = Some(now);
            out.push(i);
        }
        again
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_opens_to_what_was_captured_and_damage_is_found() {
        let hash = WorldHashParts {
            total: 9,
            parts: vec![("Pos".into(), 4), ("resource:Score".into(), 5)],
        };
        let b = blob(KIND_GAME, 0b101, 77, (8, &hash), b"state");
        let a = Arrival::open(b.clone(), 77).unwrap();
        assert_eq!((a.tick, a.present, &a.hash, a.world), (77, 0b101, &hash, 8));
        assert!(matches!(a.payload, Payload::Game(ref s) if s == b"state"));
        for i in [0, 5, 8, b.len() - 1] {
            let mut bad = b.clone();
            bad[i] ^= 1;
            assert!(Arrival::open(bad, 77).is_err(), "byte {i}");
        }
        assert!(Arrival::open(b[..b.len() - 1].to_vec(), 77).is_err());
        assert!(Arrival::open(b, 78).is_err(), "another tick");
    }

    #[test]
    fn downloads_take_chunks_in_any_order_and_acks_cover_them() {
        let chunk = 4;
        let mut d = Download::new(1, 3, 10, chunk).unwrap();
        assert!(!d.put(0, b"abc", chunk), "a short chunk before the last");
        assert!(d.put(2, b"ij", chunk));
        assert!(d.put(0, b"abcd", chunk));
        assert_eq!(d.base, 1);
        assert!(d.has(1) && !d.has(0));
        assert!(!d.put(3, b"x", chunk), "past the end");
        assert!(d.put(1, b"efgh", chunk));
        assert!(d.done());
        assert_eq!(d.into_bytes(), b"abcdefghij");

        let mut t = Transfer::new(1, 3);
        t.ready(std::sync::Arc::new(vec![0; 10]), chunk);
        let now = Instant::now();
        let mut due = Vec::new();
        let resend = Duration::from_millis(50);
        assert_eq!(t.due(now, 2, resend, usize::MAX, &mut due), 0);
        assert_eq!(due, [0, 1], "the window");
        t.due(now, 2, resend, usize::MAX, &mut due);
        assert!(due.is_empty(), "sent, not due again yet");
        assert_eq!(t.ack(0, &[0b10]), 1);
        assert_eq!(t.base, 0);
        assert_eq!(t.due(now + resend, 3, resend, 1, &mut due), 1, "chunk 0 again");
        assert_eq!(due, [0], "at most one");
        assert_eq!(t.ack(1, &[0b10]), 2);
        assert_eq!(t.base, 3);
        assert!(t.done());
        assert!(Download::new(1, 3, MAX_STATE + 1, chunk).is_none());
    }

    #[test]
    fn a_transfer_of_many_chunks_slides_its_window_to_the_end() {
        let chunk = 10;
        let mut t = Transfer::new(1, 0);
        t.ready(std::sync::Arc::new(vec![0; chunk * 1000 + 3]), chunk);
        let (now, mut due, mut sent) = (Instant::now(), Vec::new(), 0);
        while !t.done() {
            t.due(now, usize::MAX, Duration::from_secs(1), usize::MAX, &mut due);
            assert!(!due.is_empty() && due.len() <= SPAN, "the span at most");
            sent += due.len();
            // The odd chunks arrive first, then the rest.
            let base = t.base;
            let mut bits = [0u8; SPAN / 8];
            for &i in due.iter().filter(|&&i| i % 2 == 1) {
                let k = (i - base) as usize;
                bits[k / 8] |= 1 << (k % 8);
            }
            t.ack(base, &bits);
            t.ack(due.last().unwrap() + 1, &[]);
        }
        assert_eq!(sent, 1001, "every chunk once");
    }
}
