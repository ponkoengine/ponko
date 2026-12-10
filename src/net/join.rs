//! Joining a running lockstep session ([`Net`](super::Net)): the state a
//! joiner loads, how the host captures it and how it travels.
//!
//! The host captures the simulation at a tick boundary `C` (the state
//! before tick `C` runs) into one blob, sends it in chunks while the
//! session goes on, and keeps every input from `C` for the joiner; the
//! joiner loads the blob, runs the ticks since `C` from those inputs and
//! takes part from a tick the host picks. `book/src/networking.md`,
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

use crate::jobs::Job;
use crate::perf::Instant;
use crate::reflect::{SaveFormat, WorldCapture, WorldHashParts};

/// A simulation's state for players who join a running lockstep session,
/// for a game whose simulation isn't (only) in the ECS world: give it with
/// [`Net::join_state`](super::Net::join_state) on every peer.
///
/// Without one, the engine sends its own: the world's reflected components
/// and resources ([`WorldReflect::save`]) and its arrangement (the order
/// queries visit entities in and the ids the next spawns get,
/// [`World::save_arrangement`]).
///
/// ```
/// use ponko::net::{JoinState, Net};
/// use ponko::prelude::*;
///
/// /// A simulation kept outside the ECS, behind a shared handle.
/// struct Board(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
///
/// impl JoinState for Board {
///     fn capture(&mut self, _world: &World, out: &mut Vec<u8>) {
///         out.extend_from_slice(&self.0.lock().unwrap());
///     }
///     fn restore(&mut self, _world: &mut World, bytes: &[u8]) -> Result<(), String> {
///         *self.0.lock().unwrap() = bytes.to_vec();
///         Ok(())
///     }
/// }
///
/// let board = std::sync::Arc::new(std::sync::Mutex::new(vec![0u8; 64]));
/// let net = Net::host("127.0.0.1:0", 4).unwrap().join_state(Board(board.clone()));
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
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), String>;
}

/// How a join went, on the joiner and on the host that captured the state
/// ([`Net::join_stats`](super::Net::join_stats)). Times this peer didn't
/// measure are zero.
///
/// ```
/// assert!(ponko::net::Net::default().join_stats().is_none());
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
    /// hash is worked out here: from the copy, on the job).
    /// Only the copy happens here; the encoding runs on a job, unless
    /// `inline`.
    pub(super) fn take(
        id: u32,
        world: &World,
        tick: u64,
        present: u8,
        game: Option<&mut dyn JoinState>,
        inline: bool,
        sections: Vec<(&'static str, u64)>,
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
                let (ecs, hash) = super::desync::with_sections(WorldHashParts::of(world), &sections);
                let mut bytes = Vec::new();
                game.capture(world, &mut bytes);
                spawn(Box::new(move || blob(KIND_GAME, present, tick, (ecs, &hash), &bytes)))
            }
            None => {
                // Only a copy here; the hash, the save and the arrangement
                // are made from it on the job (`WorldCapture`).
                let mut capture = WorldCapture::new();
                capture.capture(world);
                spawn(Box::new(move || {
                    let (ecs, hash) = super::desync::with_sections(capture.hash_parts(), &sections);
                    let save = capture.save();
                    let mut arrangement = Vec::new();
                    capture.save_arrangement(&mut arrangement);
                    drop(capture);
                    let save = SaveFormat::Binary.encode(&save);
                    let arrangement = lz4_flex::compress_prepend_size(&arrangement);
                    let mut payload = Vec::with_capacity(8 + save.len() + arrangement.len());
                    payload.extend_from_slice(&(save.len() as u64).to_le_bytes());
                    payload.extend_from_slice(&save);
                    payload.extend_from_slice(&arrangement);
                    blob(KIND_WORLD, present, tick, (ecs, &hash), &payload)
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

fn blob(kind: u8, present: u8, tick: u64, (ecs, hash): (u64, &WorldHashParts), payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(24 + hash.parts.len() * 24 + payload.len());
    body.extend_from_slice(&hash.total.to_le_bytes());
    body.extend_from_slice(&(hash.parts.len().min(u16::MAX as usize) as u16).to_le_bytes());
    for (name, h) in hash.parts.iter().take(u16::MAX as usize) {
        let name = &name.as_bytes()[..name.len().min(255)];
        body.push(name.len() as u8);
        body.extend_from_slice(name);
        body.extend_from_slice(&h.to_le_bytes());
    }
    body.extend_from_slice(&ecs.to_le_bytes());
    body.extend_from_slice(payload);
    let mut out = Vec::with_capacity(23 + body.len());
    out.extend_from_slice(MAGIC);
    out.extend([LAYOUT, kind, present]);
    out.extend_from_slice(&tick.to_le_bytes());
    out.extend_from_slice(&checksum(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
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
    /// Opens a blob, checking everything a damaged one could get wrong.
    pub(super) fn open(blob: &[u8], tick: u64) -> Result<Arrival, String> {
        let damaged = |what: &str| format!("the state from the host arrived damaged ({what}); join again");
        let mut r = super::Reader(blob);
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
            KIND_GAME => Payload::Game(r.0.to_vec()),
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
        (Payload::Game(bytes), Some(game)) => game.restore(&mut ctx.world, bytes),
        (Payload::Game(_), None) => Err("the host sent a game's own state (Net::join_state), \
                                         but this peer has no JoinState: give every peer the same one"
            .into()),
        (Payload::World { .. }, Some(_)) => Err("the host sent the engine's world, but this peer has a \
                                                 JoinState (Net::join_state): give every peer the same one"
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
        (Payload::Game(bytes), Some(game)) => game.restore(world, bytes),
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

/// The host's side of a transfer to one joiner.
pub(super) struct Transfer {
    pub(super) capture: u32,
    pub(super) tick: u64,
    /// The blob, once encoded.
    pub(super) bytes: Option<std::sync::Arc<Vec<u8>>>,
    acked: Vec<bool>,
    sent_at: Vec<Option<Instant>>,
    /// The first chunk not acknowledged.
    pub(super) base: u32,
}

impl Transfer {
    pub(super) fn new(capture: u32, tick: u64) -> Transfer {
        Transfer {
            capture,
            tick,
            bytes: None,
            acked: Vec::new(),
            sent_at: Vec::new(),
            base: 0,
        }
    }

    pub(super) fn ready(&mut self, bytes: std::sync::Arc<Vec<u8>>, chunk: usize) {
        let count = bytes.len().div_ceil(chunk);
        self.acked = vec![false; count];
        self.sent_at = vec![None; count];
        self.bytes = Some(bytes);
    }

    /// Every chunk is acknowledged.
    pub(super) fn done(&self) -> bool {
        self.bytes.is_some() && self.base as usize == self.acked.len()
    }

    /// The joiner has every chunk before `base`, and those whose bit is set
    /// in `bits` after it.
    pub(super) fn ack(&mut self, base: u32, bits: &[u8]) {
        let base = (base as usize).min(self.acked.len());
        for a in &mut self.acked[self.base as usize..base.max(self.base as usize)] {
            *a = true;
        }
        for (i, a) in self.acked.iter_mut().skip(base).take(bits.len() * 8).enumerate() {
            if bits[i / 8] >> (i % 8) & 1 != 0 {
                *a = true;
            }
        }
        while self.acked.get(self.base as usize) == Some(&true) {
            self.base += 1;
        }
    }

    /// The chunks to send now: in the window from the first unacknowledged
    /// one, those never sent or sent `resend` ago. Marks them sent.
    pub(super) fn due(&mut self, now: Instant, window: usize, resend: Duration, out: &mut Vec<u32>) {
        out.clear();
        let end = (self.base as usize + window).min(self.acked.len());
        for i in self.base as usize..end {
            if !self.acked[i] && self.sent_at[i].is_none_or(|t| now - t >= resend) {
                self.sent_at[i] = Some(now);
                out.push(i as u32);
            }
        }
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
        let a = Arrival::open(&b, 77).unwrap();
        assert_eq!((a.tick, a.present, &a.hash, a.world), (77, 0b101, &hash, 8));
        assert!(matches!(a.payload, Payload::Game(ref s) if s == b"state"));
        for i in [0, 5, 8, b.len() - 1] {
            let mut bad = b.clone();
            bad[i] ^= 1;
            assert!(Arrival::open(&bad, 77).is_err(), "byte {i}");
        }
        assert!(Arrival::open(&b[..b.len() - 1], 77).is_err());
        assert!(Arrival::open(&b, 78).is_err(), "another tick");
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
        t.due(now, 2, Duration::from_millis(50), &mut due);
        assert_eq!(due, [0, 1], "the window");
        t.due(now, 2, Duration::from_millis(50), &mut due);
        assert!(due.is_empty(), "sent, not due again yet");
        t.ack(0, &[0b10]);
        assert_eq!(t.base, 0);
        t.ack(1, &[0b10]);
        assert_eq!(t.base, 3);
        assert!(t.done());
        assert!(Download::new(1, 3, MAX_STATE + 1, chunk).is_none());
    }
}
