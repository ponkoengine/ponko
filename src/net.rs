//! Networking: two ways to keep players in one game, behind one entry,
//! [`ctx.net`](crate::ctx::Ctx::net) ([`Networking`]).
//!
//! See [Multiplayer](https://ponko.dev/guide/multiplayer.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `multiplayer.md`. Game: none. Tests:
//! `tests/net.rs`, `tests/net_replication.rs`, `tests/net_messages.rs`, `tests/net_rollback.rs`, on
//! loopback. Platforms: Linux, macOS and Windows, headless (the workspace tests in the list of
//! checks). Graphics: not involved. Missing: a reference game and a run over a real network.
//!
//! | Pick | When | Start with | Example |
//! |---|---|---|---|
//! | **Replication** ([`Replication`]) | One machine should own the truth: action, co-op, shooters, sandboxes, anything people join and leave. The server sends the state of the world, and each player's own entity moves at once | [`Game::messages`](crate::game::Game::messages) and [`Game::replication`](crate::game::Game::replication) | [`examples/net_arena`](https://github.com/ponkoengine/ponko/blob/main/examples/net_arena/main.rs) |
//! | **Lockstep** ([`Lockstep`]) | Every machine can run the whole game: strategy, tactics, huge simulations. Only the players' inputs cross the network, for 2–8 players, or up to 256 with a server that orders every tick ([`Lockstep::serve`]) | [`Game::lockstep`](crate::game::Game::lockstep), then `ctx.net.lockstep` | [`examples/lockstep.rs`](https://github.com/ponkoengine/ponko/blob/main/examples/lockstep.rs) |
//!
//! [`ctx.net.status()`](Networking::status) says where the connection is with
//! either. [`NetMessages`] is the transport under replication, and carries a
//! game's own packets: chat, lobbies, turn-based games.
//!
//! Experimental: [`parts`], what replication is built from, for a protocol of
//! your own, and rollback ([`Rollback`], [`GameRollback`]), which runs every
//! tick at once with predicted inputs and runs it again when a real one
//! differs.
//!
//! The engine drives what is there (see the table on [`Networking`]); a
//! single-player game has an offline lockstep session and nothing else.
//! Feature `steam` adds Steam relays and lobbies for both transports.
//! Feature `lobby` adds a client for a lobby server (the `lobby` module): rooms with
//! codes, matchmaking, host migration and a relay, on any platform; lockstep
//! sessions and message endpoints run through that relay with
#![cfg_attr(
    feature = "lobby",
    doc = " [`Lockstep::host_relay`] and [`NetMessages::host_relay`]."
)]
#![cfg_attr(
    not(feature = "lobby"),
    doc = " `Lockstep::host_relay` and `NetMessages::host_relay`."
)]
//! Feature `webrtc` adds peer-to-peer message endpoints over WebRTC data
//! channels (module `rtc`): browser to browser and browser to desktop, through
//! NATs with STUN, and through TURN servers when nothing else gets through.
//!
//! Browser players (a web build can't open UDP sockets) connect over
//! WebSocket: the host adds a listener with [`Lockstep::accept_web`] or
//! [`NetMessages::accept_web`] and keeps taking desktop players over UDP;
//! the browser joins with [`Lockstep::join_web`] or [`NetMessages::join_web`].
//!
//! # Lockstep
//!
//! Every peer runs the same simulation from the same inputs, so only
//! inputs cross the network.
//!
//! The host (player 0) relays inputs in a star. Tick `t` runs once every
//! player's input for `t` is in; your own input is scheduled
//! [`input_delay`](Lockstep::input_delay) ticks ahead, which hides the round trip.
//! Every packet repeats what the other side hasn't acknowledged, so lost
//! packets cost nothing but a little bandwidth. Every
//! [`checksum_every`](Lockstep::checksum_every) ticks the peers compare a hash of
//! every reflected component and resource, and of the game's own state
//! ([`StateHash`]), and report a [`Desync`] naming the components and
//! sections that differ. A host can [resync](Lockstep::resyncs) a player whose
//! game went its own way.
//!
//! Plain UDP on std sockets (and WebSocket for browser players), polled
//! from the game thread: no async runtime, no extra thread.

#![deny(missing_docs)]

use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, ErrorKind};
use crate::perf::Instant;
use ponko_ecs::World;

#[cfg(any(test, fuzzing))]
pub(crate) mod fuzz;
mod link;
#[cfg(test)]
mod lockstep_conformance;
#[cfg(test)]
mod message_conformance;
mod messages;
pub mod parts;
mod player_key;
mod players;
mod quality;
#[cfg(test)]
mod raw_replication_conformance;
#[cfg(test)]
mod replication_conformance;
#[cfg(test)]
mod scripted;
pub use link::LinkQuality;
pub use messages::{Lane, MAX_MESSAGE_BYTES, MessageEvent, MessageStats, NetMessages, PeerId};
pub use quality::PeerQuality;

mod bind;
mod desync;
mod game_rollback;
mod gate;
mod interest;
mod join;
#[cfg(feature = "lobby")]
pub mod lobby;
mod prediction;
mod replicate;
mod rollback;
#[cfg(feature = "webrtc")]
pub mod rtc;
#[cfg(all(feature = "webrtc", target_arch = "wasm32"))]
mod rtc_browser;
#[cfg(all(feature = "webrtc", not(target_arch = "wasm32")))]
mod rtc_native;
#[cfg(all(test, feature = "webrtc", not(target_arch = "wasm32")))]
mod rtc_tests;
mod sequence;
mod served;
mod service;
pub(crate) mod snapshots;
#[cfg(any(feature = "lobby", feature = "webrtc"))]
pub mod stun;
#[cfg(all(feature = "webrtc", not(target_arch = "wasm32")))]
mod turn;
mod websocket;
pub use websocket::WebPeer;
#[cfg(target_arch = "wasm32")]
mod websocket_browser;
pub use desync::{StateHash, StateSections};
pub use game_rollback::GameRollback;
pub(crate) use game_rollback::{GameState, Runner, Session as RollbackSession};
pub use interest::{InterestConfig, InterestTier, MAX_INTEREST_TIERS};
pub(crate) use join::load as load_join;
pub use join::{JoinState, JoinStats};
pub use players::{DEFAULT_PORT, HostOptions, NetPlayer, PlayerJoined, PlayerLeft, SpawnPlayer};
#[cfg(feature = "physics")]
pub use replicate::Mover2D;
#[cfg(feature = "physics3d")]
pub use replicate::Mover3D;
pub use replicate::{
    ClientStats, Corrected, DEFAULT_BUDGET, Fields, LevelStart, LevelStarted, LevelView, MAX_EVENT_BYTES, NetEvent,
    NetId, PeerStats, Quantize, RawEvent, RawField, RawType, Replica, Replicate, ReplicateField, Replicated,
    Replication, ReplicationRole, ResendStats, Shared, on_server, replicated_bits,
};
pub use rollback::{Advance, Rollback, RollbackDesync, RollbackGame, RollbackStats};
pub use served::{
    DropReason, MAX_SERVED_INPUT_BYTES, MAX_SERVED_PLAYERS, PendingInput, PlayerDrop, PlayerLink, ServeOptions,
};
pub use service::{NetFeel, NetStatus, Networking};
pub use snapshots::{Interpolate, SnapshotConfig};

#[cfg(feature = "steam")]
mod steam_client;
#[cfg(feature = "steam")]
mod steam_messages;
#[cfg(feature = "steam")]
#[path = "net/steam.rs"]
mod steam_transport;
#[cfg(feature = "steam")]
pub use steam_client::{SteamClient, SteamLobbyId, SteamUserId};
#[cfg(feature = "steam")]
pub use steam_messages::{SteamLobby, SteamLobbyVisibility};
#[cfg(feature = "steam")]
pub use steam_transport::{steam_lobby_from_args, steam_wait_for_invite};

fn too_large(len: usize, limit: usize) -> String {
    format!(
        "lockstep input is {len} bytes (the limit is {limit}, Lockstep::input_limit); \
         send a smaller input or raise ServeOptions::max_input_bytes"
    )
}

/// The most players in one session.
pub const MAX_PLAYERS: usize = 8;
/// The ordinary lockstep input limit in bytes. [`Lockstep::serve`] can accept
/// larger inputs through [`ServeOptions::max_input_bytes`].
pub const MAX_INPUT_BYTES: usize = 1024;

const MAGIC: [u8; 4] = *b"CRBN";
/// 2: checks hash the world with `world_hash` (1 hashed its JSON save).
/// 3: players join a running session, leave it and rejoin: slots can be
/// vacant, hellos carry a rejoin token, welcomes the slot's token, and the
/// state of a running session travels in chunks.
/// 4: server-ordered input and tick fragmentation.
/// 5: a UDP host answers a hello with a cookie to send back first; hellos,
/// welcomes, refusals and goodbyes carry the joiner's nonce.
const VERSION: u8 = 5;
const HELLO: u8 = 1;
const WELCOME: u8 = 2;
const START: u8 = 3;
const INPUTS: u8 = 4;
const CHECK: u8 = 5;
const REJECT: u8 = 6;
/// "I stopped and need nothing more": peers stop resending to us.
const BYE: u8 = 7;
/// Host to joiner: one chunk of the session's state.
const SNAP: u8 = 8;
/// Joiner to host: the chunks it has.
const SNAP_ACK: u8 = 9;
/// Joiner to host: loaded and caught up; give me my slot.
const READY: u8 = 10;
/// Host to joiner: your inputs count from this tick.
const ACTIVATE: u8 = 11;
/// Host to player: your game differs from mine; take my state again.
const RESYNC: u8 = 12;
/// Player to host: I keep my inputs from this tick on; capture from there.
const RESYNC_FROM: u8 = 13;
/// Host to an address that has not proved itself: the cookie to put in the
/// next hello ([`gate`]). The numbers up to 19 are [`served`]'s.
const CHALLENGE: u8 = 20;

/// The length an input is sent with when its slot has no player at that
/// tick (inputs are at most [`MAX_INPUT_BYTES`]).
const VACANT: u16 = u16::MAX;
/// How far past the first missing tick a stream takes inputs: peers are
/// never more than `input_delay + 1` ticks apart, far less than this.
const RING: usize = 256;
const MAX_DELAY: u32 = 64;
/// How far past the inputs it has a joiner's own may start: the ticks the
/// host ran while the world was sent and loaded (over an hour at 60 a second).
const MAX_ACTIVATE_AHEAD: u64 = 1 << 18;
const PACKET: usize = 1400;
/// An INPUTS packet with nothing in it yet is this long at most: magic,
/// version, kind, player count, one acknowledgement per player, block count.
const INPUTS_HEADER: usize = 4 + 1 + 1 + 1 + 8 * MAX_PLAYERS + 1;
/// A block's header (stream, first tick, tick count) and one tick's length.
const BLOCK_HEADER: usize = 1 + 8 + 1 + 2;
// The largest input always fits a packet of its own, so `flush` can keep
// every packet within PACKET.
const _: () = assert!(INPUTS_HEADER + BLOCK_HEADER + MAX_INPUT_BYTES <= PACKET);
/// Packets one flush sends a peer at most: a joiner catching up gets many
/// ticks at once, everyone else one packet.
const FLUSH_PACKETS: usize = 16;
/// A SNAP packet's header: magic, version, kind, capture, tick, total
/// length, chunk index.
const SNAP_HEADER: usize = 4 + 1 + 1 + 4 + 8 + 8 + 4;
/// Bytes of state per SNAP packet.
const CHUNK: usize = PACKET - SNAP_HEADER;
/// Chunks in flight to one joiner at most; the acknowledgement carries a
/// bit for each.
const WINDOW: usize = 256;
/// A chunk not acknowledged this long is sent again.
const CHUNK_RESEND: Duration = Duration::from_millis(80);
/// Resend unacknowledged inputs (and keep the link alive) this often.
const RESEND: Duration = Duration::from_millis(20);
const HELLO_EVERY: Duration = Duration::from_millis(100);
/// How long a finished session keeps resending for peers that still miss
/// inputs, at most. (A browser can't wait: it says goodbye at once.)
#[cfg(not(target_arch = "wasm32"))]
const LINGER: Duration = Duration::from_secs(1);
/// A peer silent this long while we linger has left too.
const GONE: Duration = Duration::from_millis(250);
/// Receive errors in a row the UDP transport skips before it reports "no
/// packet" for this poll.
const UDP_ERROR_SKIPS: usize = 64;

/// Where a session is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockstepState {
    /// No session: one local player, inputs apply at once.
    Offline,
    /// Waiting for players to join (host) or for the host (join); a player
    /// joining a running session also downloads its state here.
    Connecting,
    /// Everyone is in; ticks run as inputs arrive.
    Running,
    /// The host went quiet for longer than [`Lockstep::timeout`] or left, or
    /// refused or dropped us (see [`Lockstep::error`]). Ticks don't run any more.
    /// A host is never lost to a player: that player's slot goes vacant.
    Lost,
}

/// A player joined or left, in the tick [`ctx.net.lockstep.player_changes`](Lockstep::player_changes)
/// reports it: the same tick on every peer.
///
/// ```
/// let change = ponko::net::PlayerChange::Left(2);
/// assert_eq!(change.player(), 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlayerChange {
    /// The player's inputs count from this tick on (a new player, or one
    /// who rejoined).
    Joined(usize),
    /// The player left or was dropped: from this tick on their slot is
    /// vacant and their input is `None`.
    Left(usize),
}

impl PlayerChange {
    /// Whose slot changed.
    #[must_use]
    pub fn player(self) -> usize {
        match self {
            Self::Joined(p) | Self::Left(p) => p,
        }
    }
}

/// The peers' games stopped matching: from `tick` on, they're different
/// games. [`Lockstep::desync`] keeps the first one (until a resync), and
/// [`Lockstep::desyncs`] says which were found since the tick before.
///
/// It names what differs: the world's reflected components and resources
/// ([`components`](Self::components)) and the game's own sections
/// ([`sections`](Self::sections), from its [`StateHash`]).
///
/// ```
/// # use ponko::prelude::*;
/// fn watch(ctx: &mut Ctx) {
///     for d in ctx.net.lockstep.desyncs() {
///         println!("tick {}: player {} differs in {:?} {:?}", d.tick, d.player, d.components, d.sections);
///     }
/// }
/// # Game::new("t", 1, 1).system(watch).run_headless(1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Desync {
    /// The first checked tick that differed.
    pub tick: u64,
    /// The player whose game differs from ours.
    pub player: usize,
    /// Reflected components (and `resource:Name`s) whose values differ.
    pub components: Vec<String>,
    /// Whether the world's reflected state differs (even if no component
    /// could be named: a check names 64 parts at most).
    pub world: bool,
    /// The game's own sections ([`StateSections`]) whose hashes differ.
    pub sections: Vec<String>,
    /// Our hash of the tick: the world's and the game's sections together.
    pub ours: u64,
    /// Theirs.
    pub theirs: u64,
    /// The report written about it ([`Lockstep::desync_reports`]), if any.
    pub report: Option<std::path::PathBuf>,
}

impl std::fmt::Display for Desync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "desync with player {} at tick {}: ", self.player, self.tick)?;
        let mut names: Vec<String> = self.components.clone();
        names.extend(self.sections.iter().map(|s| format!("section {s}")));
        if names.is_empty() {
            names.push(if self.world {
                "the world".into()
            } else {
                "the state".into()
            });
        }
        write!(f, "{} differ", names.join(", "))
    }
}

/// What a session has sent so far ([`Lockstep::stats`]).
///
/// ```
/// # use ponko::prelude::*;
/// assert_eq!(ponko::net::Lockstep::default().stats().bytes_sent, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LockstepStats {
    /// Packets sent, to all peers.
    pub packets_sent: u64,
    /// Bytes sent (UDP payload), to all peers.
    pub bytes_sent: u64,
    /// Time the session's own work took on the game thread so far:
    /// receiving, packing and sending packets, checks and captures.
    pub busy: Duration,
}

/// How far a player joining a running session is ([`Lockstep::join_progress`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinProgress {
    /// Bytes of the session's state received so far.
    pub received: usize,
    /// Bytes of the state in all (0 until the first chunk arrived).
    pub total: usize,
    /// Ticks the others ran that this peer still has to run.
    pub behind: u64,
}

/// A lockstep session: `ctx.net.lockstep`, which `ctx.net` dereferences
/// to. Start one with [`Lockstep::host`], [`Lockstep::join`] or [`Lockstep::loopback`] and
/// pass it to [`Game::lockstep`](crate::game::Game::lockstep). Without one, it is
/// offline: one player whose input applies on the next tick, so the same
/// game code runs alone and online.
///
/// Systems send their player's input with [`set_input`](Self::set_input)
/// and read everyone's with [`input`](Self::input) in simulation systems:
///
/// ```
/// use ponko::prelude::*;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize, Deserialize)]
/// struct Move(f32);
///
/// #[derive(Component)]
/// struct Pos(f32);
///
/// let world = Game::new("t", 1, 1)
///     .sim_system(|ctx: &mut Ctx| {
///         ctx.net.lockstep.set_input(&Move(1.0)); // usually from the keyboard, in a frame system
///         for player in 0..ctx.net.lockstep.players() {
///             if let Some(Move(dx)) = ctx.net.lockstep.input::<Move>(player) {
///                 ctx.world.query::<&mut Pos>().for_each(|p| p.0 += dx);
///             }
///         }
///     })
///     .run_headless_with(3, |ctx| {
///         ctx.world.spawn((Pos(0.0),));
///     });
/// # let _ = world;
/// ```
pub struct Lockstep {
    session: Option<Box<Session>>,
    /// A server-ordered session ([`Lockstep::serve`]), in place of `session`.
    served: Option<served::Served>,
    /// This player's input for the next tick it can go into.
    pending: Vec<u8>,
    /// Everyone's input for the tick that ran last.
    current: Vec<Vec<u8>>,
    /// Players present in the tick that ran last, a bit each.
    present: u8,
    /// Players who joined or left in the tick that ran last.
    changes: Vec<PlayerChange>,
    player: usize,
    players: usize,
    delay: u32,
    checksum_every: u32,
    timeout: Duration,
    state: LockstepState,
    error: Option<String>,
    /// Desyncs found, and where their reports go.
    log: desync::DesyncLog,
    /// The game's own part of the checks, if it has one.
    state_hash: Option<Box<dyn StateHash>>,
    /// Its sections, reused from check to check.
    sections: StateSections,
    /// Resyncs this peer loaded.
    resynced: u32,
    /// The game's own state for joiners, if it has one.
    join_state: Option<Box<dyn join::JoinState>>,
    /// A state that arrived and waits for the game loop to load it.
    arrival: Option<join::Arrival>,
    join_stats: Option<join::JoinStats>,
    /// Waits in a row, to back off from yielding to sleeping.
    waits: u32,
    /// Keep resending on drop until peers have our inputs (see `Drop`). Off
    /// for scripted test sessions, which step [`linger_step`](Self::linger_step)
    /// on their own clock instead.
    linger: bool,
}

impl Default for Lockstep {
    fn default() -> Self {
        Self {
            session: None,
            served: None,
            pending: Vec::new(),
            current: vec![Vec::new()],
            present: 1,
            changes: Vec::new(),
            player: 0,
            players: 1,
            delay: 0,
            checksum_every: 0,
            timeout: Duration::from_secs(10),
            state: LockstepState::Offline,
            error: None,
            log: desync::DesyncLog::default(),
            state_hash: None,
            sections: StateSections::default(),
            resynced: 0,
            join_state: None,
            arrival: None,
            join_stats: None,
            waits: 0,
            linger: true,
        }
    }
}

impl std::fmt::Debug for Lockstep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lockstep")
            .field("state", &self.state)
            .field("player", &self.player)
            .field("players", &self.players)
            .finish_non_exhaustive()
    }
}

/// A secret no other process guesses, for rejoin tokens: the standard
/// library's per-process random hash keys.
fn random_secret() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(0x005E_C2E7);
    h.finish()
}

impl Lockstep {
    /// Hosts a session for `players` players (2–8, you included as player
    /// 0) on `addr`, such as `"0.0.0.0:7777"`. Port 0 picks a free one; see
    /// [`local_addr`](Self::local_addr). The game starts once everyone joined
    /// (or [`start_with`](Self::start_with) players). Later, a player can
    /// take any vacant slot while the session runs: they download its state
    /// and catch up ("Joining a running session" in the guide).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 2).unwrap();
    /// assert!(net.local_addr().unwrap().port() != 0);
    /// ```
    ///
    /// # Errors
    ///
    /// `Invalid` unless `players` is 2 to 8; the socket's error if `addr`
    /// can't be bound (in use, not this machine's).
    pub fn host(addr: impl ToSocketAddrs, players: usize) -> Result<Lockstep, Error> {
        if !(2..=MAX_PLAYERS).contains(&players) {
            return Err(Error::new(
                ErrorKind::Invalid,
                "Lockstep: expected 2 to 8 players; pass a player count in that range",
            ));
        }
        let transport = Udp::bind(addr)?;
        Ok(Self::with(Session::new(Box::new(transport), Role::Host), 0, players))
    }

    /// Joins the session hosted at `host`, such as `"192.168.1.20:7777"`.
    /// The host decides the player count, input delay and checksum rate; both
    /// sides must use the same [`Game::seed`](crate::game::Game::seed). If
    /// the session already runs, this peer downloads its state, loads it in
    /// place of its world and catches up before its own inputs count.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let net = ponko::net::Lockstep::join("127.0.0.1:7777").unwrap();
    /// assert_eq!(net.state(), ponko::net::LockstepState::Connecting);
    /// ```
    ///
    /// # Errors
    ///
    /// If `host` doesn't resolve to an address, or no local socket can be bound.
    pub fn join(host: impl ToSocketAddrs) -> Result<Lockstep, Error> {
        let host = bind::resolve(host)?[0];
        let any: SocketAddr = if host.is_ipv4() {
            "0.0.0.0:0".parse().expect("address")
        } else {
            "[::]:0".parse().expect("address")
        };
        let transport = Udp::bind(any)?;
        Ok(Self::with(Session::new(Box::new(transport), Role::Client(host)), 0, 0))
    }

    /// Also lets browser players in: they join over WebSocket on `addr`
    /// (TCP, such as `"0.0.0.0:7778"`; port 0 picks a free one, see
    /// [`web_addr`](Self::web_addr)) with [`join_web`](Self::join_web),
    /// while desktop players keep joining over UDP. Both count towards the
    /// same players. Call it on a [`host`](Self::host).
    ///
    /// Plain `ws://`: a page served over `https://` may only open `wss://`,
    /// so put a TLS proxy (Caddy, nginx) in front of this port for one.
    /// Connections are unauthenticated, like UDP sessions.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 3).unwrap().accept_web("127.0.0.1:0").unwrap();
    /// # let _ = net;
    /// ```
    ///
    /// # Errors
    ///
    /// `Invalid` unless this is a UDP host; `Unsupported` in a browser
    /// (it can't listen); the socket's error if `addr` can't be bound.
    pub fn accept_web(mut self, addr: impl ToSocketAddrs) -> Result<Lockstep, Error> {
        if let Some(served::Served::Server(server)) = self.served.as_mut() {
            server.transport.accept_web(&bind::resolve(addr)?)?;
            return Ok(self);
        }
        let Some(session) = self.session.as_deref_mut().filter(|s| matches!(s.role, Role::Host)) else {
            return Err(Error::new(ErrorKind::Invalid, "only a host accepts browser players"));
        };
        session.transport.accept_web(&bind::resolve(addr)?)?;
        Ok(self)
    }

    /// Joins the session hosted at `url` over WebSocket, such as
    /// `"ws://192.168.1.20:7778"`: the host's [`accept_web`](Self::accept_web)
    /// address. This is how a web build joins (a browser can't open UDP
    /// sockets); a desktop game may use it too, for plain `ws://`. A page
    /// served over `https://` needs a `wss://` URL. Like [`join`](Self::join),
    /// it keeps trying until the host answers or [`timeout`](Self::timeout)
    /// passes.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::join_web("ws://127.0.0.1:7778").unwrap();
    /// assert_eq!(net.state(), ponko::net::LockstepState::Connecting);
    /// ```
    ///
    /// # Errors
    ///
    /// `Invalid` for a URL that isn't `ws://` (or `wss://` in a
    /// browser) with a host; `Unsupported` for `wss://` on the desktop.
    pub fn join_web(url: &str) -> Result<Lockstep, Error> {
        let transport = WebClientTransport(websocket::WebClient::connect(url)?);
        Ok(Self::with(
            Session::new(Box::new(transport), Role::Client(websocket::HOST)),
            0,
            0,
        ))
    }

    /// `players` sessions connected in memory, the first one hosting: for
    /// tests, or bots in one process. Run each in its own game (and thread).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let nets = ponko::net::Lockstep::loopback(2);
    /// assert_eq!(nets.len(), 2);
    /// ```
    #[must_use]
    pub fn loopback(players: usize) -> Vec<Lockstep> {
        Self::loopback_lossy(players, 0)
    }

    /// Like [`loopback`](Self::loopback), dropping one packet in `drop_one_in`
    /// (0: none), to test that games survive loss.
    #[doc(hidden)]
    #[must_use]
    pub fn loopback_lossy(players: usize, drop_one_in: u32) -> Vec<Lockstep> {
        assert!(
            (2..=MAX_PLAYERS).contains(&players),
            "Lockstep: expected 2 to 8 players; pass a player count in that range"
        );
        Local::network(players, drop_one_in, LinkQuality::new())
            .into_iter()
            .enumerate()
            .map(|(i, transport)| {
                if i == 0 {
                    Self::with(Session::new(Box::new(transport), Role::Host), 0, players)
                } else {
                    Self::with(Session::new(Box::new(transport), Role::Client(Local::addr(0))), 0, 0)
                }
            })
            .collect()
    }

    /// A session on a caller-supplied transport, hosting `players` players
    /// or joining `host`: the seam the conformance tests in
    /// `net/lockstep_conformance.rs` script. Drive it with
    /// [`ready_at`](Self::ready_at) and a simulated clock. Its rejoin
    /// tokens and its nonce are fixed, so the same script sends the same
    /// bytes.
    #[cfg(test)]
    fn transported(transport: Box<dyn Transport>, host: Option<SocketAddr>, players: usize) -> Lockstep {
        let role = host.map_or(Role::Host, Role::Client);
        let mut session = Session::new(transport, role);
        session.secret = 0x7E57;
        session.nonce = 0x7E57_0000 + u64::from(session.transport.local_addr().port());
        let mut net = Self::with(session, 0, players);
        net.linger = false;
        net
    }

    fn with(session: Session, player: usize, players: usize) -> Lockstep {
        let mut net = Lockstep::default();
        let mut session = Box::new(session);
        session.start_with = players;
        net.session = Some(session);
        net.player = player;
        net.players = players;
        net.current = vec![Vec::new(); players.max(1)];
        net.changes = Vec::with_capacity(MAX_PLAYERS);
        net.delay = 3;
        net.checksum_every = 60;
        net.state = LockstepState::Connecting;
        net
    }

    /// Schedules each input this many ticks ahead (default 3, at most 64):
    /// input sent at tick `t` is used at tick `t + delay` everywhere. More
    /// hides more latency but feels laggier; at 60 Hz, 3 ticks covers a
    /// 50 ms round trip. Set on the host.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 2).unwrap().input_delay(5);
    /// # let _ = net;
    /// ```
    ///
    /// # Panics
    ///
    /// If `ticks` is over 64.
    #[must_use]
    pub fn input_delay(mut self, ticks: u32) -> Self {
        assert!(ticks <= MAX_DELAY, "input delay is at most {MAX_DELAY} ticks");
        self.delay = ticks;
        self
    }

    /// Compares worlds every this many ticks (default 60; 0 never). Each
    /// check serializes the reflected world, so big worlds want a larger
    /// number. Set on the host.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 2).unwrap().checksum_every(300);
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn checksum_every(mut self, ticks: u32) -> Self {
        self.checksum_every = ticks;
        self
    }

    /// Adds the game's own state to the checks ([`StateHash`]): every
    /// [`checksum_every`](Self::checksum_every) ticks its sections are
    /// hashed with the world, and a [`Desync`] names those that differ.
    /// Give every peer the same kind of hook, the host too.
    ///
    /// ```
    /// use ponko::net::{Lockstep, StateSections};
    /// use ponko::prelude::*;
    ///
    /// struct Economy {
    ///     hash: u64,
    /// }
    ///
    /// let net = Lockstep::host("127.0.0.1:0", 2)
    ///     .unwrap()
    ///     .state_hash(|world: &World, sections: &mut StateSections| {
    ///         sections.hash("economy", world.resource::<Economy>().hash);
    ///     });
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn state_hash(mut self, hook: impl StateHash) -> Self {
        self.state_hash = Some(Box::new(hook));
        self
    }

    /// Resynchronises a player whose game differs from the host's, up to
    /// `max` times per player (default 0: a desync is only reported). The
    /// host's state counts: the player takes it again the way a joiner
    /// does (with the game's [`JoinState`], if it has one), runs the ticks
    /// since and goes on, without leaving the session; the others don't
    /// wait. A player who desyncs again after `max` resyncs is dropped
    /// (its slot goes vacant, and its session is lost with the reason).
    /// Set on the host, or on the server of a server-ordered session
    /// ([`Lockstep::serve`]), where the server's state counts and a client it
    /// drops is also in [`drops`](Self::drops) and may rejoin.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 4).unwrap().resyncs(3);
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn resyncs(mut self, max: u32) -> Self {
        if let Some(s) = self.session.as_deref_mut() {
            s.max_resyncs = max;
        }
        if let Some(served::Served::Server(s)) = self.served.as_mut() {
            s.max_resyncs = max;
        }
        self
    }

    /// Writes a report of every desync this peer finds into `dir` (made if
    /// missing), named `desync-t<tick>-p<this player>-vs-p<other>.txt`:
    /// the tick, both hashes part by part, and the game's
    /// [`dump`](StateHash::dump) after that tick. Both peers of a desync
    /// write one, so the two can be compared. With a dump, every check
    /// also takes one, so keep it cheap or check less often.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::join("127.0.0.1:7777").unwrap().desync_reports("desyncs");
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn desync_reports(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.log.reports = Some(dir.into());
        self
    }

    /// Gives up on a peer that's silent this long (default 10 s). A host
    /// drops the player: their slot goes vacant and the session goes on
    /// without them ([`PlayerChange::Left`]). A player whose host went
    /// quiet is [`LockstepState::Lost`], and headless runs stop. While a peer
    /// is silent, everyone waits for its inputs: a shorter timeout stalls
    /// the others less when a player's connection dies.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let net = ponko::net::Lockstep::join("127.0.0.1:7777").unwrap().timeout(std::time::Duration::from_secs(3));
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Starts the game once `players` players are in (the host counts;
    /// at least 1), instead of all of them: the other slots are vacant and
    /// players join them while the session runs. `start_with(1)` starts at
    /// once, for a server that stays up while people come and go. Set on
    /// the host.
    ///
    /// ```
    /// // A world that runs from the start; up to seven others drop in.
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 8).unwrap().start_with(1);
    /// # let _ = net;
    /// ```
    ///
    /// # Panics
    ///
    /// If `players` is 0 or more than the session's players, or on a
    /// session that isn't a host.
    #[must_use]
    pub fn start_with(mut self, players: usize) -> Self {
        assert!(
            (1..=self.players.max(1)).contains(&players),
            "start_with: expected 1 to {} players (the host counts), got {players}",
            self.players
        );
        let session = self
            .session
            .as_deref_mut()
            .filter(|s| matches!(s.role, Role::Host))
            .expect("start_with is a host's setting; call it on Lockstep::host");
        session.start_with = players;
        self
    }

    /// Asks the host for the slot that `token` (from [`token`](Self::token)
    /// before the connection dropped) belongs to: a player who lost the
    /// connection gets their own slot back, with the same mechanism as any
    /// join. If the slot was given to someone else meanwhile, or the host
    /// doesn't know the token, this joins as a new player.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::join("127.0.0.1:7777").unwrap().rejoin(0x1234_5678);
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn rejoin(mut self, token: u64) -> Self {
        if let Some(s) = self.session.as_deref_mut() {
            s.rejoin = token;
        }
        self
    }

    /// The token this player rejoins their slot with
    /// ([`rejoin`](Self::rejoin)), once the host welcomed them; keep it
    /// where the game finds it after a crash or a lost connection. The
    /// host's own slot has none.
    #[must_use]
    pub fn token(&self) -> Option<u64> {
        if let Some(served) = &self.served {
            return served.token();
        }
        self.session.as_ref().map(|s| s.token).filter(|&t| t != 0)
    }

    /// Gives the game's own state to players who join a running session,
    /// in place of the engine's world ([`JoinState`]). Every peer needs the
    /// same kind of state: give it to every peer, the host too.
    #[must_use]
    pub fn join_state(mut self, state: impl JoinState) -> Self {
        self.join_state = Some(Box::new(state));
        self
    }

    /// Makes the game's own state the whole synced state: the checks
    /// compare only its [`StateHash`] sections, and joins and resyncs send
    /// only its [`JoinState`]. The ECS world is left out of both, so each
    /// peer's world can hold its own view: its camera, the models it draws,
    /// the terrain tiles it streams, effects and UI, which differ from peer
    /// to peer (a headless server has none). A joiner's and a resynced
    /// player's world stays as it is; only the game's state is restored.
    ///
    /// For a game whose simulation lives outside the ECS (in resources the
    /// game hashes itself). What is then not checked: every entity, every
    /// component and every reflected resource. Simulation state kept in
    /// the world must go into the game's sections, or a desync in it goes
    /// unnoticed. The guide's networking chapter, "Each peer's own view",
    /// has the details.
    ///
    /// Give it to every peer, the host or server too: a peer without it
    /// still checks its world, so its checks differ from the others' at
    /// once. Needs [`state_hash`](Self::state_hash) and
    /// [`join_state`](Self::join_state) on the same peer; without either
    /// the session is lost when the game starts, with a message saying
    /// which.
    ///
    /// ```
    /// use ponko::net::{JoinState, Lockstep, StateSections};
    /// use ponko::prelude::*;
    ///
    /// /// The simulation, kept outside the ECS.
    /// struct Sim {
    ///     cells: Vec<u8>,
    /// }
    ///
    /// struct SimState;
    ///
    /// impl JoinState for SimState {
    ///     fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
    ///         out.extend_from_slice(&world.resource::<Sim>().cells);
    ///     }
    ///     fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), String> {
    ///         world.resource_mut::<Sim>().cells = bytes.to_vec();
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let net = Lockstep::host("127.0.0.1:0", 4)
    ///     .unwrap()
    ///     .state_hash(|world: &World, sections: &mut StateSections| {
    ///         sections.bytes("sim", &world.resource::<Sim>().cells);
    ///     })
    ///     .join_state(SimState)
    ///     .game_state_only();
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn game_state_only(mut self) -> Self {
        self.sections.game_only = true;
        self
    }

    /// The address this side listens on (`None` offline, and for a
    /// [`join_web`](Self::join_web) client, which listens on nothing).
    #[must_use]
    pub fn local_addr(&self) -> Option<SocketAddr> {
        let transport = match &self.served {
            Some(served) => Some(served.transport()),
            None => self.session.as_ref().map(|s| &*s.transport),
        };
        transport.map(|t| t.local_addr()).filter(|a| a.port() != 0)
    }

    /// The address browser players connect to, once
    /// [`accept_web`](Self::accept_web) opened it (`None` before, and on
    /// joining sides).
    ///
    /// ```
    /// let net = ponko::net::Lockstep::host("127.0.0.1:0", 3).unwrap().accept_web("127.0.0.1:0").unwrap();
    /// assert!(net.web_addr().unwrap().port() != 0);
    /// ```
    #[must_use]
    pub fn web_addr(&self) -> Option<SocketAddr> {
        match &self.served {
            Some(served) => served.transport().web_addr(),
            None => self.session.as_ref().and_then(|s| s.transport.web_addr()),
        }
    }

    /// Which player this is: 0 is the host (and the offline player).
    #[must_use]
    pub fn player(&self) -> usize {
        self.player
    }
    /// How many players there are (0 while joining).
    #[must_use]
    pub fn players(&self) -> usize {
        self.players
    }
    /// Where the session is.
    #[must_use]
    pub fn state(&self) -> LockstepState {
        self.state
    }
    /// Why the session was lost, if it was.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// Packets and bytes sent so far.
    pub fn stats(&self) -> LockstepStats {
        if let Some(served) = &self.served {
            return served.stats();
        }
        self.session.as_ref().map_or_else(LockstepStats::default, |s| s.stats)
    }
    /// The first desync found since the last resync, if any: from then on
    /// this game and the other player's differ. A resync clears it (on the
    /// player once it loaded the host's state, on the host once it sent
    /// it).
    #[must_use]
    pub fn desync(&self) -> Option<&Desync> {
        self.log.first.as_ref()
    }

    /// The desyncs found since the tick before the one that ran last: read
    /// them in a system to react (show a warning, collect reports). They
    /// are this peer's findings, not the same on every peer, so they must
    /// not change the simulation.
    #[must_use]
    pub fn desyncs(&self) -> &[Desync] {
        &self.log.events
    }

    /// How many times this player took the host's state again after a
    /// desync ([`resyncs`](Self::resyncs)).
    #[must_use]
    pub fn resync_count(&self) -> u32 {
        self.resynced
    }

    /// Sets this player's input for the next tick it can go into (encoded
    /// with serde as JSON). The last call before that tick wins, and the
    /// input is cleared after it's sent: set it every frame for held keys.
    /// A press is seen in one frame only, and a frame may run no tick: send
    /// whether the button is held and find the press in the simulation, or
    /// read it and call this in a simulation system, which sees each press
    /// in one tick.
    ///
    /// In a server-ordered session ([`Lockstep::serve`]) an input can be up to
    /// [`ServeOptions::max_input_bytes`] long: larger ones travel in several
    /// packets and run in one tick once the server has all of it. While
    /// earlier inputs still wait for the server, a new one waits too
    /// ([`try_set_input_bytes`](Self::try_set_input_bytes) says so).
    ///
    /// # Panics
    /// If serialization fails, or the encoded input exceeds
    /// [`input_limit`](Self::input_limit).
    pub fn set_input<T: Serialize>(&mut self, input: &T) {
        self.pending.clear();
        serde_json::to_writer(&mut self.pending, input)
            .expect("Lockstep::set_input: input serialization failed; fix the input type serializer");
        let (len, limit) = (self.pending.len(), self.input_limit());
        if len > limit {
            self.pending.clear();
            panic!("{}", too_large(len, limit));
        }
    }

    /// Like [`set_input`](Self::set_input), with bytes you encode yourself.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut net = ponko::net::Lockstep::default();
    /// net.set_input_bytes(&[1, 2, 3]);
    /// ```
    ///
    /// # Panics
    ///
    /// If `input` exceeds [`input_limit`](Self::input_limit). Use
    /// [`try_set_input_bytes`](Self::try_set_input_bytes) to handle that.
    pub fn set_input_bytes(&mut self, input: &[u8]) {
        let limit = self.input_limit();
        assert!(input.len() <= limit, "{}", too_large(input.len(), limit));
        self.pending.clear();
        self.pending.extend_from_slice(input);
    }

    /// [`set_input_bytes`](Self::set_input_bytes) that refuses an input
    /// instead of panicking, for large commands that must not be lost.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] if the input exceeds
    /// [`input_limit`](Self::input_limit), and [`ErrorKind::Limit`]
    /// if earlier inputs of a server-ordered session still wait for the
    /// server, so this one would wait too: try again next frame. Either
    /// way the input set before stays.
    pub fn try_set_input_bytes(&mut self, input: &[u8]) -> Result<(), Error> {
        let limit = self.input_limit();
        if input.len() > limit {
            return Err(Error::new(ErrorKind::Invalid, too_large(input.len(), limit)));
        }
        if !self.input_queue_has_room(input.len()) {
            return Err(Error::new(
                ErrorKind::Limit,
                "earlier lockstep inputs still wait for the server; try again next frame",
            ));
        }
        self.pending.clear();
        self.pending.extend_from_slice(input);
        Ok(())
    }

    /// `player`'s input for the current tick, or `None` if they sent none
    /// (or it isn't a `T`). Read it in simulation systems.
    #[must_use]
    pub fn input<T: DeserializeOwned>(&self, player: usize) -> Option<T> {
        let bytes = self.input_bytes(player);
        if bytes.is_empty() {
            return None;
        }
        serde_json::from_slice(bytes).ok()
    }

    /// `player`'s input for the current tick as bytes (empty if none).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::net::Lockstep::default().input_bytes(0).is_empty());
    /// ```
    pub fn input_bytes(&self, player: usize) -> &[u8] {
        self.current.get(player).map_or(&[], Vec::as_slice)
    }

    /// How many slots have a player now.
    pub(crate) fn present_players(&self) -> usize {
        (0..self.players()).filter(|&p| self.is_present(p)).count()
    }

    /// Whether `player` was in the session in the current tick: their slot
    /// had a player whose inputs count. Read it in simulation systems; it
    /// is the same on every peer.
    ///
    /// ```
    /// let net = ponko::net::Lockstep::default();
    /// assert!(net.is_present(0) && !net.is_present(1));
    /// ```
    #[must_use]
    pub fn is_present(&self, player: usize) -> bool {
        if let Some(served) = &self.served {
            return served.is_present(player);
        }
        player < MAX_PLAYERS && self.present >> player & 1 != 0
    }

    /// The players who joined or left in the current tick, in slot order.
    /// Read it in simulation systems: every peer sees the same changes in
    /// the same tick, so the simulation can react to them (give a joiner
    /// their units, hand a leaver's to the others).
    ///
    /// ```
    /// use ponko::net::PlayerChange;
    /// # fn sim(ctx: &mut ponko::prelude::Ctx) {
    /// for change in ctx.net.lockstep.player_changes() {
    ///     match *change {
    ///         PlayerChange::Joined(p) => println!("player {p} is in"),
    ///         PlayerChange::Left(p) => println!("player {p} left"),
    ///         _ => {}
    ///     }
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn player_changes(&self) -> &[PlayerChange] {
        &self.changes
    }

    /// How far joining a running session is: the state's bytes received,
    /// then the ticks still to run. `None` when this peer isn't joining a
    /// running session, or once it caught up.
    #[must_use]
    pub fn join_progress(&self) -> Option<JoinProgress> {
        if let Some(served) = &self.served {
            return served.join_progress();
        }
        let s = self.session.as_deref()?;
        if !s.late || s.caught_up {
            return None;
        }
        let (received, total) = s.download.as_ref().map_or((0, 0), |d| (d.received(), d.total()));
        let have = s.streams.iter().map(|st| st.have).min().unwrap_or(0);
        Some(JoinProgress {
            received: if s.loaded { total.max(received) } else { received },
            total,
            behind: if s.loaded { have.saturating_sub(s.next_tick) } else { 0 },
        })
    }

    /// The numbers of the last join this peer took part in: as the player
    /// who joined (download, load, catch-up) or as the host that captured
    /// the state (its size, and how long capturing held up the game).
    #[must_use]
    pub fn join_stats(&self) -> Option<JoinStats> {
        self.join_stats
    }

    /// True while this peer, having joined a running session (or taken
    /// the host's state again after a desync), runs the ticks the others
    /// ran since its state was captured. The game loop runs extra ticks
    /// per frame then.
    /// In a server-ordered session ([`Lockstep::serve`]), also while a client
    /// has more than one tick from the server it hasn't run.
    pub(crate) fn catching_up(&self) -> bool {
        if let Some(served) = &self.served {
            return served.backlog() > 1;
        }
        self.session.as_deref().is_some_and(|s| s.loaded && !s.caught_up)
    }

    /// Called once before the first tick: the game's seed must match the host's.
    pub(crate) fn begin(&mut self, seed: u64) {
        if self.sections.game_only && (self.session.is_some() || self.served.is_some()) {
            let missing = match (self.state_hash.is_none(), self.join_state.is_none()) {
                (true, true) => Some("Lockstep::state_hash and Lockstep::join_state"),
                (true, false) => Some("Lockstep::state_hash"),
                (false, true) => Some("Lockstep::join_state"),
                (false, false) => None,
            };
            if let Some(missing) = missing {
                self.lose(format!(
                    "Lockstep::game_state_only leaves the world out of the checks and joins, \
                     so the game's own state is all there is: give this peer {missing} too"
                ));
                return;
            }
        }
        if let Some(s) = self.session.as_deref_mut() {
            s.seed = seed;
        }
        if let Some(served) = &mut self.served {
            served.begin(seed);
        }
    }

    /// Called once before the first tick: a server-ordered server paces its
    /// ticks to the game's `hz`.
    pub(crate) fn pace(&mut self, hz: u32) {
        if let Some(served) = &mut self.served {
            served.pace(hz);
        }
    }

    /// Gets ready for `tick`: true once every player's input for it is in.
    pub(crate) fn ready(&mut self, tick: u64) -> bool {
        if self.session.is_none() && self.served.is_none() {
            // Offline never reads the clock.
            std::mem::swap(&mut self.current[0], &mut self.pending);
            self.pending.clear();
            return true;
        }
        let started = Instant::now();
        let ready = self.ready_at(tick, started);
        self.add_busy(started.elapsed());
        ready
    }

    /// Counts `time` as the session's own work ([`LockstepStats::busy`]).
    fn add_busy(&mut self, time: Duration) {
        if let Some(served) = &mut self.served {
            served.stats_mut().busy += time;
        } else if let Some(s) = self.session.as_deref_mut() {
            s.stats.busy += time;
        }
    }

    /// [`ready`](Self::ready) at a time the caller chooses. Every protocol
    /// timer (resends, hellos, the silence timeout) is measured against
    /// `now`, so a scripted test owns the clock.
    fn ready_at(&mut self, tick: u64, now: Instant) -> bool {
        if self.served.is_some() {
            return self.served_ready(tick, now);
        }
        let Some(s) = self.session.as_deref_mut() else {
            std::mem::swap(&mut self.current[0], &mut self.pending);
            self.pending.clear();
            return true;
        };
        if self.state == LockstepState::Lost {
            return false;
        }
        s.poll(
            now,
            &mut Settings {
                player: &mut self.player,
                players: &mut self.players,
                delay: &mut self.delay,
                checksum_every: &mut self.checksum_every,
                log: &mut self.log,
                present: &mut self.present,
            },
        );
        if let Some(welcome) = s.served_welcome.take() {
            self.become_served_client(&welcome, now);
            return self.served_ready(tick, now);
        }
        if let Some(e) = s.error.take() {
            return self.lose(e);
        }
        if let Some((blob, tick)) = s.downloaded.take() {
            let stats = self.join_stats.get_or_insert_with(Default::default);
            stats.tick = tick;
            stats.bytes = blob.len() as u64;
            stats.download = s.resync_asked.or(s.welcomed).map_or(Duration::ZERO, |w| now - w);
            match join::Arrival::open(blob, tick) {
                Ok(arrival) => self.arrival = Some(arrival),
                Err(e) => return self.lose(e),
            }
        }
        if let Some((bytes, encode)) = s.finished_capture.take()
            && let Some(stats) = &mut self.join_stats
        {
            stats.bytes = bytes;
            stats.encode = encode;
        }
        if !s.started {
            s.flush(now, self.player, self.players);
            s.transport.flush(now);
            return false;
        }
        self.state = LockstepState::Running;
        if self.current.len() != self.players {
            self.current.resize(self.players, Vec::new());
        }
        // Our input for `tick + delay`, once. A joiner's first ones are
        // empty: it ran those ticks before its inputs counted.
        let due = tick + u64::from(self.delay);
        let me = self.player;
        if s.counts(me) {
            let st = &mut s.streams[me];
            while st.have < due {
                st.push(st.have, Some(&[]));
            }
            if st.have == due {
                st.push(due, Some(&self.pending));
                self.pending.clear();
            }
        } else {
            self.pending.clear();
        }
        if matches!(s.role, Role::Host) {
            s.fill_vacant(due);
        }
        s.flush(now, self.player, self.players);
        s.transport.flush(now);
        match s.role {
            Role::Host => {
                while let Some(quiet) = s.silent_peer(now, self.timeout) {
                    let player = s.peers[quiet].player;
                    s.drop_peer(quiet, &format!("player {player} stopped answering"));
                    s.fill_vacant(due);
                }
            }
            Role::Client(_) => {
                if let Some(quiet) = s.silent_peer(now, self.timeout) {
                    let player = s.peers[quiet].player;
                    return self.lose(format!("player {player} stopped answering"));
                }
            }
        }
        // A joiner is caught up once it has no more inputs than a player
        // who keeps up: about `delay` ticks of them (or none at all).
        let have = s.streams.iter().map(|st| st.have).min().unwrap_or(0);
        if s.loaded && !s.caught_up && have <= tick + u64::from(self.delay) + 2 {
            s.caught_up = true;
            if let Some(stats) = &mut self.join_stats {
                stats.catch_up = s.loaded_at.map_or(Duration::ZERO, |t| now - t);
                stats.catch_up_ticks = tick.saturating_sub(stats.tick);
            }
        }
        if have <= tick {
            if s.host_left {
                return self.lose("the host left the session".into());
            }
            return false;
        }
        self.waits = 0;
        self.log.tick_ran();
        self.changes.clear();
        let mut present = 0u8;
        for (p, st) in s.streams.iter().enumerate() {
            self.current[p].clear();
            match st.get(tick) {
                Some(input) => {
                    self.current[p].extend_from_slice(input);
                    present |= 1 << p;
                    if self.present >> p & 1 == 0 {
                        self.changes.push(PlayerChange::Joined(p));
                    }
                }
                None if self.present >> p & 1 != 0 => self.changes.push(PlayerChange::Left(p)),
                None => {}
            }
        }
        self.present = present;
        s.next_tick = tick + 1;
        s.trim(tick + 1, me);
        true
    }

    fn lose(&mut self, error: String) -> bool {
        eprintln!("ponko lockstep: {error}");
        self.error = Some(error);
        self.state = LockstepState::Lost;
        if let Some(served) = &mut self.served {
            served.clear_fragments();
        }
        false
    }

    /// The state a joiner downloaded, for the game loop to load before
    /// tick [`Arrival::tick`](join::Arrival::tick). Then
    /// [`arrived`](Self::arrived) with how the load went.
    pub(crate) fn take_arrival(&mut self) -> Option<(join::Arrival, Option<Box<dyn JoinState>>)> {
        let arrival = self.arrival.take()?;
        Some((arrival, self.join_state.take()))
    }

    /// After the game loop loaded `arrival` into `world` (`result`, which
    /// took `load`): checks the world against the host's, then runs ticks
    /// from the arrival's on.
    pub(crate) fn arrived(
        &mut self,
        world: &World,
        arrival: &join::Arrival,
        join_state: Option<Box<dyn JoinState>>,
        result: Result<(), String>,
        load: Duration,
    ) {
        self.join_state = join_state;
        if let Some(stats) = &mut self.join_stats {
            stats.load = load;
        }
        let resync = self.session.as_deref().is_some_and(|s| s.retain_from.is_some())
            || matches!(&self.served, Some(served::Served::Client(c)) if c.resyncing());
        let what = if resync { "resyncing" } else { "joining" };
        if let Err(e) = result {
            self.lose(format!("{what} at tick {} failed: {e}", arrival.tick));
            return;
        }
        // The first check: the loaded state against the host's (or the
        // server's).
        let (reference, whose) = match &self.served {
            Some(served::Served::Client(c)) => (c.server(), "server's"),
            _ => (0, "host's"),
        };
        let (world_total, ours) = desync::full_hash(world, self.state_hash.as_deref_mut(), &mut self.sections);
        if ours.total != arrival.hash.total {
            let desync = desync::desync(
                arrival.tick,
                reference,
                (world_total, &ours),
                (arrival.world, &arrival.hash),
            );
            let mut error = format!(
                "{what} at tick {} failed: the loaded state differs from the {whose} ({desync})",
                arrival.tick
            );
            if !desync.components.is_empty() && !self.sections.game_only {
                // The common cause: entities of this peer's own view (its
                // camera, models, streamed tiles) in the world check.
                error.push_str(
                    "; if those components are each peer's own view rather than the simulation, \
                     spawn their entities with World::spawn_derived, or keep the simulation in the \
                     game's own state and give every peer Lockstep::game_state_only (the guide's \
                     \"Each peer's own view\")",
                );
            }
            self.log.first = None;
            self.log.found_without_checks(desync);
            self.lose(error);
            return;
        }
        if self.served.is_some() {
            self.served_arrived(arrival);
            return;
        }
        self.present = arrival.present;
        let Some(s) = self.session.as_deref_mut() else { return };
        let now = Instant::now();
        if resync {
            // Back in step from the captured tick on: run the ticks since
            // with the inputs kept, as a joiner does.
            s.retain_from = None;
            s.resync_asked = None;
            s.epoch += 1;
            s.diverged = false;
            s.caught_up = false;
            s.own_checks.clear();
            self.resynced += 1;
            self.log.first = None;
        }
        s.loaded = true;
        s.loaded_at = Some(now);
        s.started = true;
        s.next_tick = arrival.tick;
        for p in &mut s.peers {
            p.last_heard = now;
        }
    }

    /// After a tick ran: compares worlds when it's time, and captures the
    /// state for players joining (or resyncing) before the next tick.
    pub(crate) fn end_tick(&mut self, world: &World, tick: u64) {
        if self.served.is_some() {
            let started = Instant::now();
            self.served_end_tick(world, tick);
            self.add_busy(started.elapsed());
            return;
        }
        if self.session.is_none() {
            return;
        }
        let started = Instant::now();
        self.classic_end_tick(world, tick);
        self.add_busy(started.elapsed());
    }

    fn classic_end_tick(&mut self, world: &World, tick: u64) {
        let Some(s) = self.session.as_deref_mut() else { return };
        // The ticks before the input delay have no inputs that could be sent:
        // a joiner starts after them, or everyone would wait for it for ever.
        let begun = tick + 1 >= u64::from(self.delay);
        if begun && (s.capture_wanted || s.resync_due(tick + 1)) && s.capturing.is_none() {
            s.capture_wanted = false;
            s.joins += 1;
            let game_only = self.sections.game_only;
            let sections = desync::game_sections(world, self.state_hash.as_deref_mut(), &mut self.sections).to_vec();
            let capture = join::Capture::take(
                s.joins,
                world,
                tick + 1,
                self.present,
                self.join_state.as_deref_mut(),
                // Scripted sessions encode on their own clock.
                !self.linger,
                sections,
                game_only,
            );
            self.join_stats = Some(join::JoinStats {
                tick: tick + 1,
                capture: capture.capture,
                ..Default::default()
            });
            s.begin_transfers(&capture);
            s.capturing = Some(capture);
        }
        if self.checksum_every == 0 || !(tick + 1).is_multiple_of(u64::from(self.checksum_every)) {
            return;
        }
        let check = desync::Check::of(
            world,
            tick,
            s.epoch,
            self.state_hash.as_deref_mut(),
            &mut self.sections,
            self.log.dumps(),
        );
        // Queued on a relay transport until the next tick's poll.
        s.send_check(&check);
        s.compare_stored(&check, self.player, &mut self.log);
        s.own_checks.push_back(check);
        if s.own_checks.len() > 16 {
            s.own_checks.pop_front();
        }
    }

    /// Waits a little for packets (headless runs, between ticks). False
    /// once the session is lost.
    pub(crate) fn wait(&mut self) -> bool {
        if self.served.is_some() {
            return self.served_wait();
        }
        // Peers are usually only microseconds behind (fast-forward, loopback):
        // yield first, sleep only if the wait drags on.
        self.waits += 1;
        if self.waits < 64 {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_micros(200));
        }
        self.waited(Instant::now())
    }

    /// The clock half of [`wait`](Self::wait): gives up on connecting once
    /// the session didn't start within [`timeout`](Self::timeout), with a
    /// reason that says who joined. False once lost.
    fn waited(&mut self, now: Instant) -> bool {
        if self.state == LockstepState::Connecting {
            // Connecting has its own patience: the other side may still be starting.
            let s = self.session.as_deref_mut().expect("online");
            let since = *s.connecting_since.get_or_insert(now);
            if now - since > self.timeout {
                // Another engine version's packets are ignored, not refused
                // (STABILITY.md): say so, as it looks like silence.
                let why = match s.role {
                    Role::Client(host) if s.late => format!(
                        "the host at {host} stopped sending the session's state for {:?}",
                        self.timeout
                    ),
                    Role::Client(host) => format!(
                        "nobody answered at {host} within {:?}: no host there, a firewall in the way, \
                         or a host of another Ponko version (lockstep needs the same engine version on every peer)",
                        self.timeout
                    ),
                    Role::Host => format!(
                        "{} of {} players joined within {:?}; the others never reached this host \
                         (a firewall, a wrong address, or another Ponko version)",
                        s.peers.len() + 1,
                        s.start_with,
                        self.timeout
                    ),
                };
                return self.lose(why);
            }
        }
        self.state != LockstepState::Lost
    }

    /// One step of the goodbye (see `Drop`): keeps resending what peers
    /// still miss. True once it is over (everyone has our inputs, has left
    /// or went quiet, or `end` passed) and the BYEs are out.
    fn linger_step(&mut self, now: Instant, end: Instant) -> bool {
        let Some(s) = self.session.as_deref_mut() else {
            return true;
        };
        s.poll(
            now,
            &mut Settings {
                player: &mut self.player,
                players: &mut self.players,
                delay: &mut self.delay,
                checksum_every: &mut self.checksum_every,
                log: &mut self.log,
                present: &mut self.present,
            },
        );
        if now >= end || s.settled(now, self.player) {
            // Lost BYEs only cost the others GONE of waiting.
            for i in 0..s.peers.len() {
                let (addr, nonce) = (s.peers[i].addr, s.peers[i].nonce);
                s.begin(BYE);
                s.out.extend_from_slice(&nonce.to_le_bytes());
                s.emit(addr);
            }
            s.transport.flush(now);
            return true;
        }
        s.flush(now, self.player, self.players);
        s.transport.flush(now);
        false
    }
}

impl Lockstep {
    /// Plays a connection of `quality` between this player and the others,
    /// both ways, from the next packet on.
    pub(crate) fn simulate_link(&mut self, quality: Option<LinkQuality>) {
        if let Some(served) = &mut self.served {
            served.transport_mut().simulate(quality);
        } else if let Some(session) = &mut self.session {
            session.transport.simulate(quality);
        }
    }
}

impl Drop for Lockstep {
    /// A peer that stops (its last tick ran, or it quit) may hold inputs
    /// the others still miss, because a packet got lost: it keeps resending
    /// until every peer has them, has left too, or a second passed.
    fn drop(&mut self) {
        if self.served.is_some() {
            self.served_drop();
            return;
        }
        let Some(s) = self.session.as_deref() else { return };
        if !self.linger || !s.started || self.state == LockstepState::Lost {
            return;
        }
        // A browser can't sleep: say goodbye at once.
        #[cfg(target_arch = "wasm32")]
        {
            let now = Instant::now();
            self.linger_step(now, now);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let end = Instant::now() + LINGER.min(self.timeout);
        #[cfg(not(target_arch = "wasm32"))]
        while !self.linger_step(Instant::now(), end) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// What the host tells joining players.
struct Settings<'a> {
    player: &'a mut usize,
    players: &'a mut usize,
    delay: &'a mut u32,
    checksum_every: &'a mut u32,
    log: &'a mut desync::DesyncLog,
    /// The players present before the first tick.
    present: &'a mut u8,
}

/// One tick of a stream: a player's input, or none (the slot was vacant).
struct Entry {
    /// `u64::MAX` until it arrived.
    tick: u64,
    vacant: bool,
    data: Vec<u8>,
}

/// One player slot's inputs, by tick, from the oldest any peer may still
/// need: a joiner catching up needs every tick since its state was
/// captured, so the buffer grows while one does.
struct Stream {
    /// The first tick not received yet (everything before it is in).
    have: u64,
    /// The tick of `entries[0]`.
    base: u64,
    /// Ticks before the stream's first have no input from anyone, and the
    /// slot is vacant there if this is set.
    first: u64,
    vacant_before: bool,
    entries: VecDeque<Entry>,
    /// Entries trimmed off, kept for their buffers.
    spare: Vec<Entry>,
}

impl Stream {
    fn new(first: u64) -> Self {
        Self {
            have: first,
            base: first,
            first,
            vacant_before: false,
            entries: VecDeque::new(),
            spare: Vec::new(),
        }
    }
    /// Stores the input for `tick` (`None`: vacant).
    fn push(&mut self, tick: u64, data: Option<&[u8]>) {
        if tick < self.have || tick >= self.have + RING as u64 {
            return;
        }
        let at = (tick - self.base) as usize;
        while self.entries.len() <= at {
            let mut e = self.spare.pop().unwrap_or(Entry {
                tick: u64::MAX,
                vacant: false,
                data: Vec::new(),
            });
            e.tick = u64::MAX;
            self.entries.push_back(e);
        }
        let e = &mut self.entries[at];
        if e.tick == tick {
            return;
        }
        e.tick = tick;
        e.vacant = data.is_none();
        e.data.clear();
        e.data.extend_from_slice(data.unwrap_or(&[]));
        while self
            .entries
            .get((self.have - self.base) as usize)
            .is_some_and(|e| e.tick == self.have)
        {
            self.have += 1;
        }
    }
    /// The input for `tick` (empty if none was set), or `None` if the slot
    /// was vacant then.
    fn get(&self, tick: u64) -> Option<&[u8]> {
        if tick < self.first {
            return (!self.vacant_before).then_some(&[][..]);
        }
        let e = tick.checked_sub(self.base).and_then(|i| self.entries.get(i as usize));
        match e {
            Some(e) if e.tick == tick => (!e.vacant).then_some(&e.data[..]),
            _ => Some(&[]),
        }
    }
    /// Forgets the ticks before `floor` (never one not received yet).
    fn trim(&mut self, floor: u64) {
        let floor = floor.min(self.have);
        while self.base < floor {
            match self.entries.pop_front() {
                Some(e) => self.spare.push(e),
                None => {
                    self.base = floor;
                    break;
                }
            }
            self.base += 1;
        }
    }
}

enum Role {
    Host,
    Client(SocketAddr),
}

/// Where a peer is in joining, as the host sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Its inputs count.
    Active,
    /// Joined a running session; its state is captured at the end of the
    /// next tick.
    AwaitCapture,
    /// Downloading the state and catching up; its slot stays vacant, and
    /// the host relays it the slot's (vacant) inputs too.
    Syncing,
    /// Caught up: its inputs count from this tick.
    Activating(u64),
}

struct Peer {
    addr: SocketAddr,
    /// The joiner's nonce, from its hello (on a client, its own).
    nonce: u64,
    player: usize,
    /// Per stream: the first tick this peer doesn't have.
    acked: [u64; MAX_PLAYERS],
    /// Per stream: what we last sent it up to.
    sent: [u64; MAX_PLAYERS],
    last_heard: Instant,
    last_sent: Option<Instant>,
    /// Sent us inputs, so it knows the game started.
    running: bool,
    /// Said BYE: it stopped and needs nothing more.
    left: bool,
    phase: Phase,
    /// The state on its way to this joiner (host).
    transfer: Option<Box<join::Transfer>>,
    last_activate: Option<Instant>,
    /// Host: where taking the host's state again after a desync is.
    resync: Resync,
    /// Host: resyncs this player was given; its checks from before the
    /// last one are stale.
    resyncs: u32,
    /// Host: this player's game differs from ours; compare no more until
    /// it resynced.
    diverged: bool,
}

/// Where a player taking the host's state again is, as the host sees it.
enum Resync {
    None,
    /// Told to resync, with our check of the tick that differed; resent
    /// until the player answers.
    Asking(Box<desync::Check>, Option<Instant>),
    /// The player keeps its inputs from this tick; the next capture from
    /// there on is its.
    Await(u64),
    /// The capture is on its way.
    Sending,
}

struct Session {
    transport: Box<dyn Transport>,
    role: Role,
    peers: Vec<Peer>,
    streams: Vec<Stream>,
    started: bool,
    seed: u64,
    last_hello: Option<Instant>,
    /// Client: this session's nonce, and the host's cookie once it sent one.
    nonce: u64,
    cookie: [u8; messages::COOKIE],
    /// Host: checks the addresses of joiners, where the transport doesn't.
    gate: Option<Box<gate::Gate>>,
    /// Host: players dropped lately (address, nonce), who are told so while
    /// they go on sending.
    dropped: VecDeque<(SocketAddr, u64)>,
    last_start: Option<Instant>,
    connecting_since: Option<Instant>,
    error: Option<String>,
    own_checks: VecDeque<desync::Check>,
    /// Peers' checks for ticks we haven't checked yet: (player, check).
    their_checks: VecDeque<(usize, desync::Check)>,
    /// Host: resyncs a player gets before a desync drops it.
    max_resyncs: u32,
    /// Client: resyncs loaded; our checks carry it.
    epoch: u32,
    /// Client: our game differs from the host's; compare no more until a
    /// resync.
    diverged: bool,
    /// Client: resyncing; keep every input from this tick on.
    retain_from: Option<u64>,
    /// Client: when the host asked for the resync under way.
    resync_asked: Option<Instant>,
    out: Vec<u8>,
    buf: Vec<u8>,
    stats: LockstepStats,
    /// Host: players in at which the game starts.
    start_with: usize,
    /// Host: makes rejoin tokens unguessable.
    secret: u64,
    /// Host: each slot's rejoin token (0: never had a player).
    tokens: [u64; MAX_PLAYERS],
    /// Host: joins so far, numbering captures and tokens.
    joins: u32,
    /// Host: a joiner waits for a capture at the end of the next tick.
    capture_wanted: bool,
    /// Host: the capture being encoded.
    capturing: Option<join::Capture>,
    /// Client: this player's token, and the one to rejoin with.
    token: u64,
    rejoin: u64,
    /// Client: welcomed into a running session.
    late: bool,
    welcomed: Option<Instant>,
    download: Option<join::Download>,
    /// A complete download, with the tick it is from.
    downloaded: Option<(Vec<u8>, u64)>,
    loaded: bool,
    loaded_at: Option<Instant>,
    /// Ran every tick the others had after loading.
    caught_up: bool,
    /// The tick its inputs count from, once the host said so.
    activated: Option<u64>,
    last_ready: Option<Instant>,
    /// The host said BYE.
    host_left: bool,
    /// The next tick to run.
    next_tick: u64,
    /// Host: who was in when the game started, a bit each.
    start_mask: u8,
    /// Host: (bytes, encoding time) of the capture that finished last.
    finished_capture: Option<(u64, Duration)>,
    /// Client: chunks arrived since the last acknowledgement.
    got_chunks: bool,
    /// Chunk numbers to send, reused.
    due: Vec<u32>,
    /// Client: a server-ordered host welcomed us ([`Lockstep::serve`]); the
    /// session turns into a server-ordered client with this packet.
    served_welcome: Option<Vec<u8>>,
}

impl Session {
    fn new(transport: Box<dyn Transport>, role: Role) -> Self {
        Self {
            transport: Slowed::over(transport),
            role,
            peers: Vec::new(),
            streams: Vec::new(),
            started: false,
            seed: 0,
            last_hello: None,
            nonce: random_secret(),
            cookie: [0; messages::COOKIE],
            gate: None,
            dropped: VecDeque::new(),
            last_start: None,
            connecting_since: None,
            error: None,
            own_checks: VecDeque::new(),
            their_checks: VecDeque::new(),
            max_resyncs: 0,
            epoch: 0,
            diverged: false,
            retain_from: None,
            resync_asked: None,
            out: Vec::with_capacity(PACKET),
            buf: vec![0; 64 * 1024],
            stats: LockstepStats::default(),
            start_with: 0,
            secret: random_secret(),
            tokens: [0; MAX_PLAYERS],
            joins: 0,
            capture_wanted: false,
            capturing: None,
            token: 0,
            rejoin: 0,
            late: false,
            welcomed: None,
            download: None,
            downloaded: None,
            loaded: false,
            loaded_at: None,
            caught_up: false,
            activated: None,
            last_ready: None,
            host_left: false,
            next_tick: 0,
            start_mask: 0,
            finished_capture: None,
            got_chunks: false,
            due: Vec::new(),
            served_welcome: None,
        }
    }

    fn poll(&mut self, now: Instant, settings: &mut Settings) {
        if self.streams.is_empty() && matches!(self.role, Role::Host) {
            self.streams = (0..*settings.players)
                .map(|_| Stream::new(u64::from(*settings.delay)))
                .collect();
        }
        if let Some(e) = self.transport.error() {
            self.error = Some(e);
        }
        while let Some((from, n)) = self.transport.recv(&mut self.buf) {
            let packet = std::mem::take(&mut self.buf);
            self.receive(from, &packet[..n], now, settings);
            self.buf = packet;
            if self.served_welcome.is_some() {
                // The rest is for the server-ordered client this becomes.
                return;
            }
        }
        // A player who is gone leaves a vacant slot; a host who is gone
        // ends the session.
        while let Some((addr, why)) = self.transport.departed() {
            match self.role {
                Role::Client(host) if addr == host => {
                    self.error.get_or_insert_with(|| why.to_owned());
                }
                Role::Host => {
                    if let Some(i) = self.peers.iter().position(|p| p.addr == addr) {
                        let reason = format!("player {} {why}", self.peers[i].player);
                        self.drop_peer(i, &reason);
                    }
                }
                Role::Client(_) => {}
            }
        }
        match self.role {
            Role::Host => {
                if !self.started && self.peers.len() + 1 >= self.start_with.max(1) {
                    self.start(now, settings);
                }
                if self.started && self.last_start.is_none_or(|t| now - t >= RESEND) {
                    self.last_start = Some(now);
                    for i in 0..self.peers.len() {
                        if !self.peers[i].running && self.peers[i].phase == Phase::Active {
                            // The WELCOME goes again with every START: a
                            // peer that missed it ignores the START, and its
                            // next HELLO's answer alone gets through too
                            // rarely on a link that drops what arrives
                            // after something newer (a relay's unreliable
                            // lane under reordering).
                            self.welcome(i, settings);
                            let addr = self.peers[i].addr;
                            self.begin(START);
                            self.out.push(self.start_mask);
                            self.emit(addr);
                        }
                    }
                }
                self.serve_joiners(now);
            }
            Role::Client(host) => {
                if self.peers.is_empty() && self.last_hello.is_none_or(|t| now - t >= HELLO_EVERY) {
                    self.last_hello = Some(now);
                    self.begin(HELLO);
                    gate::Hello::write(&mut self.out, self.seed, self.rejoin, self.nonce, &self.cookie);
                    self.emit(host);
                }
                self.join_steps(now, host);
                self.resync_steps(now, host);
            }
        }
    }

    /// Host: the captured state on its way to each joiner, and the tick
    /// their inputs count from once they caught up.
    fn serve_joiners(&mut self, now: Instant) {
        if let Some(capture) = &mut self.capturing
            && let Some((bytes, encode)) = capture.poll()
        {
            let (id, len) = (capture.id, bytes.len());
            let bytes = std::sync::Arc::new(bytes);
            for p in &mut self.peers {
                if let Some(t) = p.transfer.as_mut().filter(|t| t.capture == id) {
                    t.ready(bytes.clone(), CHUNK);
                }
            }
            self.capturing = None;
            self.finished_capture = Some((len as u64, encode));
        }
        for i in 0..self.peers.len() {
            let p = &mut self.peers[i];
            match &mut p.resync {
                Resync::Sending => self.send_chunks(i, now),
                Resync::Asking(check, last) if last.is_none_or(|t| now - t >= RESEND) => {
                    *last = Some(now);
                    let mut out = std::mem::take(&mut self.out);
                    out.clear();
                    out.extend_from_slice(&MAGIC);
                    out.extend([VERSION, RESYNC]);
                    out.extend_from_slice(&p.resyncs.to_le_bytes());
                    check.write(&mut out);
                    self.out = out;
                    let addr = self.peers[i].addr;
                    self.emit(addr);
                }
                _ => {}
            }
            match self.peers[i].phase {
                Phase::Syncing => self.send_chunks(i, now),
                Phase::Activating(tick) if self.peers[i].last_activate.is_none_or(|t| now - t >= RESEND) => {
                    self.peers[i].last_activate = Some(now);
                    let addr = self.peers[i].addr;
                    self.begin(ACTIVATE);
                    self.out.extend_from_slice(&tick.to_le_bytes());
                    self.emit(addr);
                }
                _ => {}
            }
        }
    }

    /// Host: the chunks of peer `i`'s transfer that are due.
    fn send_chunks(&mut self, i: usize, now: Instant) {
        let Some(t) = self.peers[i].transfer.as_mut() else {
            return;
        };
        let Some(bytes) = t.bytes.clone() else { return };
        t.due(now, WINDOW, CHUNK_RESEND, usize::MAX, &mut self.due);
        let (capture, tick, addr) = (t.capture, t.tick, self.peers[i].addr);
        for k in 0..self.due.len() {
            let index = self.due[k] as usize;
            let chunk = &bytes[index * CHUNK..((index + 1) * CHUNK).min(bytes.len())];
            self.begin(SNAP);
            self.out.extend_from_slice(&capture.to_le_bytes());
            self.out.extend_from_slice(&tick.to_le_bytes());
            self.out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            self.out.extend_from_slice(&(index as u32).to_le_bytes());
            self.out.extend_from_slice(chunk);
            self.emit(addr);
        }
    }

    /// Client: acknowledges the state's chunks, and once it is loaded and
    /// caught up, asks for its slot.
    fn join_steps(&mut self, now: Instant, host: SocketAddr) {
        if !self.late || self.activated.is_some() {
            return;
        }
        let due = self.last_ready.is_none_or(|t| now - t >= RESEND);
        if self.loaded && self.caught_up {
            if due {
                self.last_ready = Some(now);
                self.send_simple(host, READY);
            }
            return;
        }
        if !due && !self.got_chunks {
            return;
        }
        self.got_chunks = false;
        self.last_ready = Some(now);
        self.send_snap_ack(host);
    }

    /// Client: says which chunks of the state it has (all of the last
    /// one once it is complete).
    fn send_snap_ack(&mut self, host: SocketAddr) {
        let (capture, base) = match &self.download {
            Some(d) => (d.capture, d.base),
            // All of it: the download is complete.
            None if self.joins != 0 => (self.joins, u32::MAX),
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
        self.emit(host);
    }

    /// Sends the packet in `out`.
    fn emit(&mut self, to: SocketAddr) {
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += self.out.len() as u64;
        self.transport.send(to, &self.out);
    }

    fn begin(&mut self, kind: u8) {
        self.out.clear();
        self.out.extend_from_slice(&MAGIC);
        self.out.push(VERSION);
        self.out.push(kind);
    }
    fn send_simple(&mut self, to: SocketAddr, kind: u8) {
        self.begin(kind);
        self.emit(to);
    }
    fn reject(&mut self, to: SocketAddr, nonce: u64, why: u8) {
        self.begin(REJECT);
        self.out.extend_from_slice(&nonce.to_le_bytes());
        self.out.push(why);
        self.emit(to);
    }

    /// Host: the slot a new player gets, if one is vacant: one that never
    /// had a player first, so that players who dropped find theirs free
    /// when they rejoin.
    fn vacant_slot(&self, players: usize) -> Option<usize> {
        let taken = |s: usize| self.peers.iter().any(|p| p.player == s);
        let free = (1..players).filter(|&s| !taken(s));
        free.clone().find(|&s| self.tokens[s] == 0).or_else(|| free.min())
    }

    fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant, settings: &mut Settings) {
        let mut r = Reader(packet);
        if r.take(4) != Some(&MAGIC[..]) || r.u8() != Some(VERSION) {
            return;
        }
        let Some(kind) = r.u8() else { return };
        let known = self.peers.iter().position(|p| p.addr == from);
        if let Some(i) = known {
            self.peers[i].last_heard = now;
        }
        match (kind, &self.role) {
            (HELLO, Role::Host) => self.hello(from, r, now, settings),
            (CHALLENGE, Role::Client(host)) if from == *host && self.peers.is_empty() => {
                if r.u64() == Some(self.nonce)
                    && let Some(cookie) = r.take(messages::COOKIE)
                {
                    self.cookie.copy_from_slice(cookie);
                    // Send it back in this poll.
                    self.last_hello = None;
                }
            }
            (WELCOME, Role::Client(host)) if from == *host && self.peers.is_empty() => {
                if r.u64() != Some(self.nonce) {
                    return;
                }
                let (Some(player), Some(players), Some(delay), Some(every), Some(token), Some(late)) =
                    (r.u8(), r.u8(), r.u32(), r.u32(), r.u64(), r.u8())
                else {
                    return;
                };
                let (player, players) = (player as usize, players as usize);
                if player == 0 || player >= players || players > MAX_PLAYERS || delay > MAX_DELAY {
                    return;
                }
                *settings.player = player;
                *settings.players = players;
                *settings.delay = delay;
                *settings.checksum_every = every;
                self.token = token;
                self.late = late != 0;
                self.welcomed = Some(now);
                if !self.late {
                    self.streams = (0..players).map(|_| Stream::new(u64::from(delay))).collect();
                }
                self.peers.push(Peer::new(from, self.nonce, 0, now));
            }
            (served::WELCOME, Role::Client(host)) if from == *host && self.peers.is_empty() => {
                if r.u64() == Some(self.nonce) {
                    self.served_welcome = Some(packet.to_vec());
                }
            }
            (START, Role::Client(host)) if from == *host && !self.peers.is_empty() && !self.started && !self.late => {
                *settings.present = r.u8().unwrap_or(u8::MAX);
                self.start(now, settings);
            }
            (REJECT, Role::Client(host)) if from == *host => {
                if r.u64() != Some(self.nonce) {
                    return;
                }
                self.error = Some(match r.u8() {
                    Some(1) => "the host uses a different Game::seed".into(),
                    Some(3) => "the host dropped this player from the session (it went quiet for too long); \
                                rejoin with Lockstep::rejoin and the token"
                        .into(),
                    Some(4) => "the host dropped this player from the session: its game desynced again after \
                                the resyncs the host allows (Lockstep::resyncs)"
                        .into(),
                    _ => "the session is full".into(),
                });
            }
            (INPUTS, Role::Host) if known.is_none() && self.started => {
                // A player the host dropped, still sending: tell it.
                if let Some(&(_, nonce)) = self.dropped.iter().find(|d| d.0 == from) {
                    self.reject(from, nonce, 3);
                }
            }
            (INPUTS, _) => self.receive_inputs(from, r, settings),
            (BYE, Role::Host) => {
                if let Some(i) = known.filter(|&i| r.u64() == Some(self.peers[i].nonce)) {
                    let reason = format!("player {} left", self.peers[i].player);
                    self.drop_peer(i, &reason);
                }
            }
            (BYE, Role::Client(_)) => {
                if let Some(i) = known.filter(|&i| r.u64() == Some(self.peers[i].nonce)) {
                    self.peers[i].left = true;
                    self.host_left = true;
                }
            }
            (CHECK, _) => {
                let Some(i) = known else { return };
                let Some(check) = desync::Check::read(&mut r) else {
                    return;
                };
                self.receive_check(i, check, *settings.player, settings.log);
            }
            (RESYNC, Role::Client(host))
                if from == *host && self.started && (!self.late || self.activated.is_some()) =>
            {
                let host = *host;
                let Some(epoch) = r.u32() else { return };
                let Some(check) = desync::Check::read(&mut r) else {
                    return;
                };
                // Asks for a resync we already loaded: stale.
                if epoch <= self.epoch {
                    return;
                }
                if !self.diverged {
                    self.diverged = true;
                    match self.own_checks.iter().find(|c| c.tick == check.tick) {
                        Some(own) => {
                            if let Some(d) = own.compare(&check, 0) {
                                settings.log.found(d, own, &check, *settings.player);
                            }
                        }
                        None => eprintln!(
                            "ponko lockstep: the host found this game differs at tick {}",
                            check.tick
                        ),
                    }
                }
                // Inputs from the next tick to run on stay until the state
                // arrives, so the ticks since its capture can run again.
                let from_tick = *self.retain_from.get_or_insert(self.next_tick);
                self.resync_asked.get_or_insert(now);
                self.begin(RESYNC_FROM);
                self.out.extend_from_slice(&from_tick.to_le_bytes());
                self.out.extend_from_slice(&epoch.to_le_bytes());
                self.emit(host);
            }
            (RESYNC_FROM, Role::Host) => {
                let (Some(i), Some(tick), Some(epoch)) = (known, r.u64(), r.u32()) else {
                    return;
                };
                let p = &mut self.peers[i];
                if matches!(p.resync, Resync::Asking(..)) && epoch == p.resyncs {
                    p.resync = Resync::Await(tick);
                }
            }
            (SNAP, Role::Client(host)) if from == *host && !self.late_download() => {
                let (Some(capture), Some(tick), Some(total), Some(index)) = (r.u32(), r.u64(), r.u64(), r.u32()) else {
                    return;
                };
                if self.retain_from.is_none() || self.downloaded.is_some() || capture == self.joins {
                    // A chunk of a state we have: say so again.
                    self.got_chunks |= capture == self.joins;
                    return;
                }
                if self.download.as_ref().is_none_or(|d| d.capture != capture) {
                    // A resync captures from a tick whose inputs we kept.
                    if self.retain_from.is_some_and(|from| tick < from) {
                        return;
                    }
                    let Some(d) = join::Download::new(capture, tick, total, CHUNK) else {
                        self.error = Some(format!(
                            "the host's state is {total} bytes, more than a player takes ({} at most)",
                            join::MAX_STATE
                        ));
                        return;
                    };
                    self.download = Some(d);
                }
                let Some(d) = self.download.as_mut() else { return };
                if d.put(index, r.0, CHUNK) {
                    self.got_chunks = true;
                }
                if d.done()
                    && let Some(d) = self.download.take()
                {
                    let tick = d.tick;
                    self.joins = d.capture;
                    self.downloaded = Some((d.into_bytes(), tick));
                }
            }
            (SNAP, Role::Client(host)) if from == *host && self.late_download() && self.downloaded.is_none() => {
                let (Some(capture), Some(tick), Some(total), Some(index)) = (r.u32(), r.u64(), r.u64(), r.u32()) else {
                    return;
                };
                if self.download.as_ref().is_none_or(|d| d.capture != capture) {
                    let Some(d) = join::Download::new(capture, tick, total, CHUNK) else {
                        self.error = Some(format!(
                            "the host's state is {total} bytes, more than a joiner takes ({} at most)",
                            join::MAX_STATE
                        ));
                        return;
                    };
                    self.download = Some(d);
                    // Inputs from the captured tick on.
                    self.streams = (0..*settings.players).map(|_| Stream::new(tick)).collect();
                }
                let Some(d) = self.download.as_mut() else { return };
                if d.put(index, r.0, CHUNK) {
                    self.got_chunks = true;
                    // Downloading is progress: the connecting patience starts over.
                    self.connecting_since = Some(now);
                }
                if d.done()
                    && let Some(d) = self.download.take()
                {
                    let tick = d.tick;
                    self.joins = d.capture;
                    self.downloaded = Some((d.into_bytes(), tick));
                }
            }
            (SNAP_ACK, Role::Host) => {
                let (Some(i), Some(capture), Some(base)) = (known, r.u32(), r.u32()) else {
                    return;
                };
                let Some(bits) = r.take(WINDOW / 8) else { return };
                if let Some(t) = self.peers[i].transfer.as_mut().filter(|t| t.capture == capture) {
                    t.ack(base, bits);
                    // A resync is over once the player has all of it.
                    if t.done() && matches!(self.peers[i].resync, Resync::Sending) {
                        self.finish_resync(i, settings.log);
                    }
                }
            }
            (READY, Role::Host) => {
                let Some(i) = known else { return };
                // Only a joiner that loaded the whole state says it.
                if self.peers[i].phase == Phase::Syncing {
                    // Its inputs count from the first tick not filled vacant yet.
                    let player = self.peers[i].player;
                    let tick = self.streams[player].have;
                    let p = &mut self.peers[i];
                    p.phase = Phase::Activating(tick);
                    p.transfer = None;
                    p.last_activate = None;
                    // The slot's inputs are its own from now on.
                    p.acked[player] = tick;
                }
            }
            (ACTIVATE, Role::Client(host)) if from == *host && self.late && self.loaded => {
                let Some(tick) = r.u64() else { return };
                if self.activated.is_none() {
                    let have = self.streams[*settings.player].have;
                    if tick.saturating_sub(have) > MAX_ACTIVATE_AHEAD {
                        self.error = Some(format!(
                            "the host starts this player's inputs at tick {tick}, but the game is near tick {have}"
                        ));
                        return;
                    }
                    self.activated = Some(tick);
                    // Until `tick` the slot was vacant: the host relayed
                    // that much, and the rest is the same.
                    let st = &mut self.streams[*settings.player];
                    while st.have < tick {
                        st.push(st.have, None);
                    }
                }
            }
            _ => {}
        }
    }

    /// Host: a player asks to join (or rejoin, with a token).
    fn hello(&mut self, from: SocketAddr, mut r: Reader, now: Instant, settings: &mut Settings) {
        let Some(hello) = gate::Hello::read(&mut r) else { return };
        let known = self.peers.iter().any(|p| p.addr == from && p.nonce == hello.nonce);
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
            self.reject(from, hello.nonce, 1);
            return;
        }
        self.dropped.retain(|d| d.0 != from);
        let players = *settings.players;
        let i = match self.peers.iter().position(|p| p.addr == from) {
            Some(i) => i,
            None => {
                // A rejoin replaces the old connection if the host still has it.
                let mine = (1..players).find(|&s| rejoin != 0 && self.tokens[s] == rejoin);
                if let Some(slot) = mine
                    && let Some(old) = self.peers.iter().position(|p| p.player == slot)
                {
                    self.drop_peer(old, &format!("player {slot} rejoined from {from}"));
                }
                let Some(slot) = mine.or_else(|| self.vacant_slot(players)) else {
                    self.reject(from, hello.nonce, 2);
                    return;
                };
                if mine.is_none() {
                    self.joins += 1;
                    let n = u64::from(self.joins) << 8 | slot as u64;
                    self.tokens[slot] = join::checksum(&[self.secret.to_le_bytes(), n.to_le_bytes()].concat()) | 1;
                }
                let mut peer = Peer::new(from, hello.nonce, slot, now);
                if self.started {
                    peer.phase = Phase::AwaitCapture;
                    peer.acked = [u64::MAX; MAX_PLAYERS];
                    self.capture_wanted = true;
                }
                self.peers.push(peer);
                self.peers.len() - 1
            }
        };
        // The same address again may be a new attempt.
        self.peers[i].nonce = hello.nonce;
        self.welcome(i, settings);
    }

    /// Host: tells peer `i` its player number and the session's settings.
    fn welcome(&mut self, i: usize, settings: &Settings) {
        let p = &self.peers[i];
        let (addr, nonce, player, late) = (p.addr, p.nonce, p.player, p.phase != Phase::Active);
        self.begin(WELCOME);
        self.out.extend_from_slice(&nonce.to_le_bytes());
        self.out.push(player as u8);
        self.out.push(*settings.players as u8);
        self.out.extend_from_slice(&settings.delay.to_le_bytes());
        self.out.extend_from_slice(&settings.checksum_every.to_le_bytes());
        self.out.extend_from_slice(&self.tokens[player].to_le_bytes());
        self.out.push(u8::from(late));
        self.emit(addr);
    }

    /// Host: a capture before tick `capture.tick` is on its way to every
    /// player waiting for one; their inputs start at that tick.
    fn begin_transfers(&mut self, capture: &join::Capture) {
        for p in &mut self.peers {
            if matches!(p.resync, Resync::Await(from) if capture.tick >= from) {
                p.resync = Resync::Sending;
                p.transfer = Some(Box::new(join::Transfer::new(capture.id, capture.tick)));
            }
            if p.phase == Phase::AwaitCapture {
                p.phase = Phase::Syncing;
                p.transfer = Some(Box::new(join::Transfer::new(capture.id, capture.tick)));
                p.acked = [capture.tick; MAX_PLAYERS];
                p.sent = [capture.tick; MAX_PLAYERS];
            }
        }
    }

    /// Host: peer `i` is gone; its slot is vacant from the first tick the
    /// host has no input of it for.
    fn drop_peer(&mut self, i: usize, why: &str) {
        let peer = self.peers.remove(i);
        self.dropped.push_back((peer.addr, peer.nonce));
        if self.dropped.len() > 2 * MAX_PLAYERS {
            self.dropped.pop_front();
        }
        if peer.phase == Phase::Active || matches!(peer.phase, Phase::Activating(_)) {
            eprintln!(
                "ponko lockstep: {why}; their slot is vacant from tick {}",
                self.streams.get(peer.player).map_or(0, |s| s.have)
            );
        }
        if self.peers.iter().all(|p| p.phase != Phase::AwaitCapture) {
            self.capture_wanted = false;
        }
    }

    /// Host: fills every slot without a player whose inputs count with
    /// vacant ticks up to `tick`.
    fn fill_vacant(&mut self, tick: u64) {
        for slot in 1..self.streams.len() {
            if self.counts(slot) {
                continue;
            }
            let st = &mut self.streams[slot];
            while st.have <= tick {
                st.push(st.have, None);
            }
        }
    }

    /// Whether `slot`'s inputs come from a player (not filled vacant by the
    /// host). On a client, for its own slot only.
    fn counts(&self, slot: usize) -> bool {
        match self.role {
            Role::Host => {
                slot == 0
                    || self
                        .peers
                        .iter()
                        .any(|p| p.player == slot && matches!(p.phase, Phase::Active | Phase::Activating(_)))
            }
            Role::Client(_) => !self.late || self.activated.is_some(),
        }
    }

    /// The game is on: from now on silence counts against peers. On the
    /// host, `present` becomes the players in.
    fn start(&mut self, now: Instant, settings: &mut Settings) {
        self.started = true;
        for p in &mut self.peers {
            p.last_heard = now;
        }
        if matches!(self.role, Role::Host) {
            *settings.present = self.peers.iter().fold(1, |m, p| m | 1 << p.player);
        }
        let present = *settings.present;
        self.start_mask = present;
        for (slot, st) in self.streams.iter_mut().enumerate() {
            st.vacant_before = present >> slot & 1 == 0;
        }
    }

    fn receive_inputs(&mut self, from: SocketAddr, mut r: Reader, settings: &mut Settings) {
        let Some(i) = self.peers.iter().position(|p| p.addr == from) else {
            return;
        };
        let players = *settings.players;
        if self.streams.len() != players {
            return;
        }
        if matches!(self.role, Role::Client(_)) && !self.started && !self.late {
            // START, which says who is in, comes first: the host sends it
            // until our inputs arrive, and those inputs come again.
            return;
        }
        self.peers[i].running = true;
        let Some(n) = r.u8() else { return };
        for acked in self.peers[i].acked.iter_mut().take(n as usize) {
            let Some(have) = r.u64() else { return };
            *acked = (*acked).max(have);
        }
        let Some(count) = r.u8() else { return };
        for _ in 0..count {
            let (Some(stream), Some(first), Some(ticks)) = (r.u8(), r.u64(), r.u8()) else {
                return;
            };
            let stream = stream as usize;
            // Only the host relays others' inputs; a client may only send
            // its own, once they count.
            let peer = &self.peers[i];
            let allowed = stream < players
                && match self.role {
                    Role::Host => stream == peer.player && matches!(peer.phase, Phase::Active | Phase::Activating(_)),
                    Role::Client(_) => stream != *settings.player || (self.late && self.activated.is_none()),
                };
            if allowed && let Phase::Activating(_) = peer.phase {
                self.peers[i].phase = Phase::Active;
            }
            for t in 0..u64::from(ticks) {
                let Some(len) = r.u16() else { return };
                let data = if len == VACANT {
                    None
                } else {
                    let Some(data) = r.take(len as usize) else { return };
                    Some(data)
                };
                // Ticks past u64::MAX: a forged packet.
                let Some(tick) = first.checked_add(t) else { return };
                // Only the host decides that a slot is vacant.
                if allowed && (data.is_some() || matches!(self.role, Role::Client(_))) {
                    self.streams[stream].push(tick, data);
                }
            }
        }
    }

    /// Whether we send peer `peer` stream `s`: the host relays every other
    /// player's inputs (a joiner's own slot too, while it is vacant), a
    /// client only its own once they count.
    fn relays(&self, peer: &Peer, s: usize, me: usize) -> bool {
        match self.role {
            Role::Host => s != peer.player || peer.phase == Phase::Syncing,
            Role::Client(_) => s == me && self.counts(me),
        }
    }

    /// Sends each peer the inputs it doesn't have yet, and our acks.
    fn flush(&mut self, now: Instant, me: usize, players: usize) {
        let joining = self.late && !self.streams.is_empty();
        if !(self.started || joining) || self.streams.len() != players {
            return;
        }
        for i in 0..self.peers.len() {
            if self.peers[i].phase == Phase::AwaitCapture {
                continue;
            }
            let peer = &self.peers[i];
            let fresh = (0..players).any(|s| self.relays(peer, s, me) && self.streams[s].have > peer.sent[s]);
            if !fresh && peer.last_sent.is_some_and(|t| now - t < RESEND) {
                continue;
            }
            // One packet, or several when the streams don't fit in one
            // (large inputs from many players, a joiner catching up): every
            // stream gets its turn, and no packet goes over PACKET.
            let mut sent = peer.sent;
            let mut cursor = peer.acked;
            let mut done = [false; MAX_PLAYERS];
            for (s, d) in done.iter_mut().enumerate().take(players) {
                *d = !self.relays(peer, s, me);
            }
            for _ in 0..FLUSH_PACKETS {
                self.begin(INPUTS);
                self.out.push(players as u8);
                for st in &self.streams {
                    self.out.extend_from_slice(&st.have.to_le_bytes());
                }
                let count_at = self.out.len();
                self.out.push(0);
                let mut more = false;
                for s in 0..players {
                    if done[s] {
                        continue;
                    }
                    let st = &self.streams[s];
                    let first = cursor[s].max(st.base);
                    if first >= st.have {
                        done[s] = true;
                        continue;
                    }
                    // The block's header and its first tick go together.
                    // They always fit an empty packet (asserted next to PACKET).
                    if self.out.len() + BLOCK_HEADER + st.get(first).map_or(0, <[u8]>::len) > PACKET {
                        more = true;
                        continue;
                    }
                    let ticks_at = self.out.len() + 9;
                    self.out.push(s as u8);
                    self.out.extend_from_slice(&first.to_le_bytes());
                    self.out.push(0);
                    let mut ticks = 0u8;
                    let mut t = first;
                    while t < st.have && ticks < u8::MAX {
                        let data = st.get(t);
                        if self.out.len() + 2 + data.map_or(0, <[u8]>::len) > PACKET {
                            break;
                        }
                        match data {
                            Some(data) => {
                                self.out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                                self.out.extend_from_slice(data);
                            }
                            None => self.out.extend_from_slice(&VACANT.to_le_bytes()),
                        }
                        ticks += 1;
                        t += 1;
                    }
                    self.out[ticks_at] = ticks;
                    self.out[count_at] += 1;
                    sent[s] = sent[s].max(t);
                    cursor[s] = t;
                    if t < st.have {
                        more = true;
                    } else {
                        done[s] = true;
                    }
                }
                let addr = self.peers[i].addr;
                self.emit(addr);
                if !more {
                    break;
                }
            }
            let peer = &mut self.peers[i];
            peer.sent = sent;
            peer.last_sent = Some(now);
        }
    }

    /// Forgets inputs no peer can need again: those before `tick` (the
    /// next to run here, `me` the local player) that every peer we send
    /// them to has.
    fn trim(&mut self, tick: u64, me: usize) {
        for s in 0..self.streams.len() {
            // A resyncing player runs the ticks since the capture again.
            let mut floor = self.retain_from.map_or(tick, |from| tick.min(from));
            for p in &self.peers {
                if p.phase != Phase::AwaitCapture && self.relays(p, s, me) {
                    floor = floor.min(p.acked[s]);
                }
            }
            self.streams[s].trim(floor);
        }
    }

    /// Every peer has all the inputs we send it, or has left.
    fn settled(&self, now: Instant, me: usize) -> bool {
        self.peers.iter().all(|p| {
            let has_all = match self.role {
                Role::Host => (0..self.streams.len()).all(|s| s == p.player || p.acked[s] >= self.streams[s].have),
                Role::Client(_) => p.acked[me] >= self.streams[me].have,
            };
            has_all || p.left || p.phase != Phase::Active || now - p.last_heard > GONE
        })
    }

    /// A peer silent for longer than `timeout`.
    fn silent_peer(&self, now: Instant, timeout: Duration) -> Option<usize> {
        self.peers.iter().position(|p| now - p.last_heard > timeout)
    }

    fn send_check(&mut self, check: &desync::Check) {
        self.begin(CHECK);
        check.write(&mut self.out);
        for i in 0..self.peers.len() {
            let addr = self.peers[i].addr;
            self.emit(addr);
        }
    }

    /// Compares a fresh own check with peers' checks that arrived first.
    fn compare_stored(&mut self, own: &desync::Check, me: usize, log: &mut desync::DesyncLog) {
        let mut stored = std::mem::take(&mut self.their_checks);
        stored.retain(|(player, theirs)| {
            if theirs.tick != own.tick {
                return theirs.tick > own.tick;
            }
            self.compare(*player, own, theirs, me, log);
            false
        });
        self.their_checks = stored;
    }

    /// A peer's check arrived: compared with ours of its tick, or kept
    /// until we have that.
    fn receive_check(&mut self, i: usize, check: desync::Check, me: usize, log: &mut desync::DesyncLog) {
        let p = &mut self.peers[i];
        let player = p.player;
        if matches!(self.role, Role::Host) {
            // From before the player's last resync: stale.
            if check.epoch < p.resyncs {
                return;
            }
            // From after it, with the last acknowledgement lost: it is over.
            if !matches!(p.resync, Resync::None | Resync::Asking(..)) {
                self.finish_resync(i, log);
            }
        }
        if self.diverged_from(player) {
            return;
        }
        let own_checks = std::mem::take(&mut self.own_checks);
        match own_checks.iter().find(|c| c.tick == check.tick) {
            Some(own) => self.compare(player, own, &check, me, log),
            None => {
                self.their_checks.push_back((player, check));
                if self.their_checks.len() > 64 {
                    self.their_checks.pop_front();
                }
            }
        }
        self.own_checks = own_checks;
    }

    /// Host: peer `i` has the state it resyncs from; compare with it again.
    fn finish_resync(&mut self, i: usize, log: &mut desync::DesyncLog) {
        let p = &mut self.peers[i];
        p.transfer = None;
        p.resync = Resync::None;
        p.diverged = false;
        let player = p.player;
        if log.first.as_ref().is_some_and(|d| d.player == player) {
            log.first = None;
        }
    }

    /// Whether we stopped comparing with `player` (its game differs, until
    /// a resync).
    fn diverged_from(&self, player: usize) -> bool {
        match self.role {
            Role::Host => self.peers.iter().any(|p| p.player == player && p.diverged),
            Role::Client(_) => self.diverged,
        }
    }

    /// Our check against `player`'s of the same tick: a desync is
    /// reported, and the host asks the player to resync (or drops it).
    fn compare(
        &mut self,
        player: usize,
        own: &desync::Check,
        theirs: &desync::Check,
        me: usize,
        log: &mut desync::DesyncLog,
    ) {
        if self.diverged_from(player) {
            return;
        }
        let Some(d) = own.compare(theirs, player) else { return };
        log.found(d, own, theirs, me);
        let Some(i) = self.peers.iter().position(|p| p.player == player) else {
            self.diverged = true;
            return;
        };
        if matches!(self.role, Role::Client(_)) {
            self.diverged = true;
            return;
        }
        let p = &mut self.peers[i];
        p.diverged = true;
        // Only a player whose inputs count resyncs; a joiner's own load
        // check fails its join instead.
        if self.max_resyncs == 0 || p.phase != Phase::Active {
            return;
        }
        if p.resyncs >= self.max_resyncs {
            let (addr, nonce, n) = (p.addr, p.nonce, p.resyncs);
            self.reject(addr, nonce, 4);
            self.drop_peer(i, &format!("player {player} desynced again after {n} resyncs"));
            return;
        }
        p.resyncs += 1;
        p.resync = Resync::Asking(Box::new(own.copy()), None);
    }

    /// Host: a player resyncing waits for a capture before tick `tick`.
    fn resync_due(&self, tick: u64) -> bool {
        self.peers
            .iter()
            .any(|p| matches!(p.resync, Resync::Await(from) if tick >= from))
    }

    /// Client: downloading the state of the running session it joins.
    fn late_download(&self) -> bool {
        self.late && !self.loaded
    }

    /// Client: acknowledges the chunks of a resync's state.
    fn resync_steps(&mut self, now: Instant, host: SocketAddr) {
        if self.late_download() {
            return;
        }
        let due = self.download.is_some() && self.last_ready.is_none_or(|t| now - t >= RESEND);
        if !due && !self.got_chunks {
            return;
        }
        self.got_chunks = false;
        self.last_ready = Some(now);
        self.send_snap_ack(host);
    }
}

impl Peer {
    fn new(addr: SocketAddr, nonce: u64, player: usize, now: Instant) -> Self {
        Self {
            addr,
            nonce,
            player,
            acked: [0; MAX_PLAYERS],
            sent: [0; MAX_PLAYERS],
            last_heard: now,
            last_sent: None,
            running: false,
            left: false,
            phase: Phase::Active,
            transfer: None,
            last_activate: None,
            resync: Resync::None,
            resyncs: 0,
            diverged: false,
        }
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes(b.try_into().expect("2 bytes")))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
    }
}

/// Moves packets: UDP, or memory for loopback sessions.
trait Transport: Send {
    fn send(&mut self, to: SocketAddr, data: &[u8]);
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)>;
    fn local_addr(&self) -> SocketAddr;
    /// Whether a packet from `addr` proves that its sender receives there:
    /// false where the source of a datagram is only what it says.
    fn proves(&self, addr: SocketAddr) -> bool {
        let _ = addr;
        true
    }
    /// Plays a connection of `quality` over it, both ways.
    fn simulate(&mut self, quality: Option<LinkQuality>) {
        let _ = quality;
    }
    /// A failure the transport found on its own (a lobby that couldn't be joined).
    fn error(&mut self) -> Option<String> {
        None
    }
    /// A peer the carrier knows is gone, with why (the lobby relay: a
    /// member left the room), so the session ends at once instead of after
    /// the silence timeout.
    fn departed(&mut self) -> Option<(SocketAddr, &'static str)> {
        None
    }
    /// The Steam client and lobby, for Steam sessions.
    #[cfg(feature = "steam")]
    fn steam(&self) -> Option<(&SteamClient, Option<SteamLobbyId>)> {
        None
    }
    /// Starts taking browser players over WebSocket on `addr` (hosts).
    fn accept_web(&mut self, addrs: &[SocketAddr]) -> Result<(), Error> {
        let _ = addrs;
        Err(Error::new(
            ErrorKind::Unsupported,
            "this transport can't take browser players",
        ))
    }
    /// Where browser players connect, once [`accept_web`](Self::accept_web) ran.
    fn web_addr(&self) -> Option<SocketAddr> {
        None
    }
    /// After the session's sends of one poll, at the session's `now`: for
    /// transports that queue packets for a carrier of their own (the lobby
    /// relay), which follows the session's clock.
    fn flush(&mut self, now: Instant) {
        let _ = now;
    }
    /// The lobby connection under a relay session.
    #[cfg(feature = "lobby")]
    fn lobby_mut(&mut self) -> Option<&mut lobby::LobbyClient> {
        None
    }
}

/// A transport over a line that can be made bad while it runs
/// ([`Networking::simulate_link`]).
struct Slowed {
    inner: Box<dyn Transport>,
    line: link::Line,
    begun: Instant,
}
impl Slowed {
    fn over(inner: Box<dyn Transport>) -> Box<dyn Transport> {
        Box::new(Self {
            inner,
            line: link::Line::default(),
            begun: Instant::now(),
        })
    }
    /// Really sends what leaves the line by `now`.
    fn let_out(&mut self, now: Duration) {
        while let Some((to, bytes)) = self.line.next_out(now) {
            self.inner.send(to, &bytes);
        }
    }
}
impl Transport for Slowed {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        if self.line.is_on() {
            self.line.send(self.begun.elapsed(), to, data);
        } else {
            self.inner.send(to, data);
        }
    }
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        if !self.line.is_on() {
            return self.inner.recv(buf);
        }
        let now = self.begun.elapsed();
        self.let_out(now);
        for _ in 0..256 {
            let Some((from, n)) = self.inner.recv(buf) else { break };
            self.line.receive(now, from, &buf[..n]);
        }
        let (from, bytes) = self.line.next_in(now)?;
        buf[..bytes.len()].copy_from_slice(&bytes);
        Some((from, bytes.len()))
    }
    fn local_addr(&self) -> SocketAddr {
        self.inner.local_addr()
    }
    fn proves(&self, addr: SocketAddr) -> bool {
        self.inner.proves(addr)
    }
    fn simulate(&mut self, quality: Option<LinkQuality>) {
        self.line.set(quality);
    }
    fn error(&mut self) -> Option<String> {
        self.inner.error()
    }
    fn departed(&mut self) -> Option<(SocketAddr, &'static str)> {
        self.inner.departed()
    }
    #[cfg(feature = "steam")]
    fn steam(&self) -> Option<(&SteamClient, Option<SteamLobbyId>)> {
        self.inner.steam()
    }
    fn accept_web(&mut self, addrs: &[SocketAddr]) -> Result<(), Error> {
        self.inner.accept_web(addrs)
    }
    fn web_addr(&self) -> Option<SocketAddr> {
        self.inner.web_addr()
    }
    fn flush(&mut self, now: Instant) {
        self.let_out(self.begun.elapsed());
        self.inner.flush(now);
    }
    #[cfg(feature = "lobby")]
    fn lobby_mut(&mut self) -> Option<&mut lobby::LobbyClient> {
        self.inner.lobby_mut()
    }
}
impl Drop for Slowed {
    /// The goodbyes don't wait on a slow line: nobody polls it again.
    fn drop(&mut self) {
        if self.line.is_on() {
            self.let_out(Duration::MAX);
            self.inner.flush(Instant::now());
        }
    }
}

struct Udp {
    socket: UdpSocket,
    /// Browser players' connections, on hosts that take them.
    #[cfg(not(target_arch = "wasm32"))]
    web: Option<websocket::WebListener>,
    /// Which to read first on the next poll, so neither starves the other.
    #[cfg(not(target_arch = "wasm32"))]
    web_first: bool,
}
impl Udp {
    fn bind(addr: impl ToSocketAddrs) -> Result<Udp, Error> {
        Ok(Udp {
            socket: bind::udp(addr)?,
            #[cfg(not(target_arch = "wasm32"))]
            web: None,
            #[cfg(not(target_arch = "wasm32"))]
            web_first: false,
        })
    }

    fn recv_udp(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        // Windows reports an earlier send to a closed port as a receive
        // error; skip those. A socket that only fails must not hold the
        // game thread, so give up for this poll after a few in a row: the
        // silence timeout then ends the session.
        for _ in 0..UDP_ERROR_SKIPS {
            match self.socket.recv_from(buf) {
                Ok((n, from)) => return Some((from, n)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
                Err(_) => {}
            }
        }
        None
    }
}
impl Transport for Udp {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(web) = self.web.as_mut().filter(|_| websocket::WebListener::owns(to)) {
            web.send(to, data);
            return;
        }
        // Lost packets are resent anyway; a full buffer is a lost packet.
        let _ = self.socket.send_to(data, to);
    }
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(web) = self.web.as_mut() {
            self.web_first = !self.web_first;
            return if self.web_first {
                web.recv(buf).or_else(|| self.recv_udp(buf))
            } else {
                self.recv_udp(buf)
                    .or_else(|| self.web.as_mut().and_then(|w| w.recv(buf)))
            };
        }
        self.recv_udp(buf)
    }
    fn local_addr(&self) -> SocketAddr {
        self.socket.local_addr().expect("bound socket")
    }
    fn proves(&self, addr: SocketAddr) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.web.is_some() {
            return websocket::WebListener::owns(addr);
        }
        let _ = addr;
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn accept_web(&mut self, addrs: &[SocketAddr]) -> Result<(), Error> {
        self.web = Some(bind::web(addrs)?);
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    fn accept_web(&mut self, addrs: &[SocketAddr]) -> Result<(), Error> {
        let _ = addrs;
        Err(Error::new(ErrorKind::Unsupported, "a browser can't accept connections"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn web_addr(&self) -> Option<SocketAddr> {
        self.web.as_ref().and_then(|w| w.local_addr().ok())
    }
}

/// No transport: what a session keeps once its transport moved on (a
/// client that turned into a server-ordered one).
struct Gone;
impl Transport for Gone {
    fn send(&mut self, _to: SocketAddr, _data: &[u8]) {}
    fn recv(&mut self, _buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        None
    }
    fn local_addr(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 0))
    }
}

/// A client's WebSocket to its host: every packet goes to the host, and
/// everything heard comes from [`websocket::HOST`].
struct WebClientTransport(websocket::WebClient);
impl Transport for WebClientTransport {
    fn send(&mut self, _to: SocketAddr, data: &[u8]) {
        // Not connected yet or a full queue: lost, and resent like UDP.
        self.0.send(data);
    }
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        self.0.recv(buf).map(|n| (websocket::HOST, n))
    }
    fn local_addr(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 0))
    }
    fn error(&mut self) -> Option<String> {
        self.0.take_error()
    }
}

/// A packet in memory: who sent it, its bytes, and when it may arrive
/// (since the network's start; zero: at once).
type Packet = (SocketAddr, Vec<u8>, Duration);

struct Local {
    me: SocketAddr,
    rx: mpsc::Receiver<Packet>,
    peers: std::sync::Arc<Vec<mpsc::Sender<Packet>>>,
    drop_one_in: u32,
    sent: u32,
    /// What the link does to packets (`Lockstep::serve_loopback`): loss, delay
    /// and jitter on the wall clock from `epoch`.
    link: LinkQuality,
    epoch: Instant,
    /// Packets received from the channel that may not arrive yet.
    held: Vec<Packet>,
}
impl Local {
    fn addr(i: usize) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 1 + i as u16))
    }
    /// `endpoints` transports connected in memory, endpoint `i` at
    /// [`addr`](Self::addr)`(i)`.
    fn network(endpoints: usize, drop_one_in: u32, link: LinkQuality) -> Vec<Local> {
        let (txs, rxs): (Vec<_>, Vec<_>) = (0..endpoints).map(|_| mpsc::channel()).unzip();
        let txs = std::sync::Arc::new(txs);
        let epoch = Instant::now();
        rxs.into_iter()
            .enumerate()
            .map(|(i, rx)| Local {
                me: Local::addr(i),
                rx,
                peers: txs.clone(),
                drop_one_in,
                sent: i as u32,
                link,
                epoch,
                held: Vec::new(),
            })
            .collect()
    }
}
impl Transport for Local {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        self.sent = self.sent.wrapping_add(1);
        // Drop about one in `drop_one_in`, scattered: dropping exactly every
        // nth packet can lock onto one peer when a sender sends n packets
        // per poll, so that peer would never hear from it.
        let mix = (u64::from(self.sent) | u64::from(self.me.port()) << 32).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        if self.drop_one_in > 0 && (mix >> 40).is_multiple_of(u64::from(self.drop_one_in)) {
            return;
        }
        let due = if self.link.is_perfect() {
            Duration::ZERO
        } else {
            let index = usize::from(self.me.port()) - 1;
            match self.link.arrival(index, u64::from(self.sent), self.epoch.elapsed()) {
                Some(due) => due,
                None => return,
            }
        };
        if let Some(tx) = self.peers.get(to.port() as usize - 1) {
            let _ = tx.send((self.me, data.to_vec(), due));
        }
    }
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        let (from, data) = if self.link.is_perfect() {
            let (from, data, _) = self.rx.try_recv().ok()?;
            (from, data)
        } else {
            // A delayed link: the packet due first among those that arrived.
            while let Ok(packet) = self.rx.try_recv() {
                self.held.push(packet);
            }
            let now = self.epoch.elapsed();
            let first = (0..self.held.len())
                .filter(|&i| self.held[i].2 <= now)
                .min_by_key(|&i| (self.held[i].2, i))?;
            let (from, data, _) = self.held.remove(first);
            (from, data)
        };
        let n = data.len().min(buf.len());
        buf[..n].copy_from_slice(&data[..n]);
        Some((from, n))
    }
    fn local_addr(&self) -> SocketAddr {
        self.me
    }
}

/// The `steamworks` crate behind the Steam transports, for the parts of Steam
/// that Ponko doesn't wrap (feature `steam`).
///
/// **Unstable**: a Ponko release may move to another `steamworks` version,
/// patch releases too, so code that names these types may stop compiling.
/// Ponko's own Steam API ([`SteamClient`], [`SteamLobbyId`], [`SteamUserId`],
/// [`SteamLobby`]) doesn't change with it. Reach the client underneath with
/// [`SteamClient::unstable_steamworks`].
#[cfg(feature = "steam")]
pub use steamworks as unstable_steamworks;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::WorldReflect;

    #[test]
    fn streams_fill_in_order_and_ignore_old_ticks() {
        let mut s = Stream::new(2);
        assert_eq!(s.have, 2);
        s.push(3, Some(b"b"));
        assert_eq!(s.have, 2, "tick 2 is missing");
        s.push(2, Some(b"a"));
        assert_eq!(s.have, 4);
        s.push(2, Some(b"x"));
        assert_eq!(s.get(2), Some(&b"a"[..]), "duplicates are ignored");
        assert_eq!(s.get(0), Some(&[][..]), "ticks before the delay are empty");
        s.vacant_before = true;
        assert_eq!(s.get(0), None, "or vacant, for a slot nobody had at the start");
        s.push(4, None);
        assert_eq!((s.have, s.get(4)), (5, None), "a vacant tick");
        s.push(5 + RING as u64, Some(b"far"));
        assert_eq!(s.entries.len(), 3, "a tick too far ahead isn't stored");
    }

    #[test]
    fn streams_keep_what_peers_may_need_and_reuse_trimmed_buffers() {
        let mut s = Stream::new(0);
        for t in 0..100 {
            s.push(t, Some(&[t as u8; 8]));
        }
        s.trim(60);
        assert_eq!((s.base, s.entries.len(), s.spare.len()), (60, 40, 60));
        assert_eq!(s.get(60), Some(&[60u8; 8][..]));
        s.trim(500);
        assert_eq!(s.base, 100, "never past what arrived");
        let spare = s.spare.len();
        s.push(100, Some(b"z"));
        assert_eq!(s.spare.len(), spare - 1, "a trimmed entry is reused");
    }

    #[test]
    fn checks_name_the_components_that_differ() {
        let mut a = World::new();
        a.reflect::<crate::d2::Transform>();
        a.spawn((crate::d2::Transform::default(),));
        let mut b = World::new();
        b.reflect::<crate::d2::Transform>();
        b.spawn((crate::d2::Transform::at(glam::vec2(1.0, 0.0)),));
        let (ca, cb) = (desync::Check::plain(&a, 5), desync::Check::plain(&b, 5));
        // The check is the public world hash, part by part.
        assert_eq!(ca.hash.total, crate::reflect::world_hash(&a));
        assert!(ca.compare(&desync::Check::plain(&a, 5), 1).is_none());
        let d = ca.compare(&cb, 1).expect("different");
        assert_eq!(d.components, ["Transform2D"]);
        let mut out = Vec::new();
        cb.write(&mut out);
        let back = desync::Check::read(&mut Reader(&out)).unwrap();
        assert_eq!((back.tick, back.hash), (cb.tick, cb.hash));
    }

    #[test]
    fn checks_name_resources_and_parts_only_one_side_has() {
        #[derive(serde::Serialize, serde::Deserialize, Default)]
        struct Score(u32);
        let make = |score: u32| {
            let mut w = World::new();
            w.reflect::<crate::d2::Transform>();
            w.reflect_resource::<Score>();
            w.insert_resource(Score(score));
            w
        };
        let (a, mut b) = (make(1), make(2));
        let d = desync::Check::plain(&a, 9)
            .compare(&desync::Check::plain(&b, 9), 2)
            .expect("different");
        assert_eq!(d.components, ["resource:Score"]);
        b.insert_resource(Score(1));
        b.spawn((crate::d2::Transform::default(),));
        let d = desync::Check::plain(&a, 9)
            .compare(&desync::Check::plain(&b, 9), 2)
            .expect("different");
        assert_eq!(d.components, ["Transform2D"], "a component only one side has");
    }
}
