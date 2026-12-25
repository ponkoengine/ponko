//! Networking: two ways to keep players in one game, behind one entry,
//! [`ctx.net`](crate::ctx::Ctx::net) ([`Networking`]).
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::net::NetStatus;
//!
//! fn status_line(ctx: &Ctx) -> String {
//!     match ctx.net.status() {
//!         NetStatus::Offline => "Not connected".into(),
//!         NetStatus::Connecting => "Connecting...".into(),
//!         NetStatus::Online { players } => format!("{players} players"),
//!         NetStatus::Failed(why) => why, // a sentence for the player
//!         _ => String::new(),
//!     }
//! }
//! ```
//!
//! See [Multiplayer](https://ponko.dev/guide/multiplayer.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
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

// The protocols and transports are the crate `ponko_net` (crates/ponko_net),
// which knows nothing of the engine. Here is what needs the engine:
// replication, the players' list, sessions in `ctx.net`, and rollback of a
// whole game.

#![deny(missing_docs)]

mod engine_world;
#[cfg(any(test, fuzzing))]
pub(crate) mod fuzz;
mod game_rollback;
mod nearby;
mod player_key;
mod players;
pub(crate) mod poses;
#[cfg(test)]
mod raw_replication_conformance;
mod replicate;
#[cfg(test)]
mod replication_conformance;
mod service;

#[cfg(feature = "lobby")]
pub use ponko_net::lobby;
#[cfg(feature = "webrtc")]
pub use ponko_net::rtc;
#[cfg(any(feature = "lobby", feature = "webrtc"))]
pub use ponko_net::stun;
pub use ponko_net::{
    Advance, Desync, DropReason, InterestConfig, InterestTier, Interpolate, JoinProgress, JoinState, JoinStats, Lane,
    LinkQuality, Lockstep, LockstepState, LockstepStats, MAX_INPUT_BYTES, MAX_INTEREST_TIERS, MAX_MESSAGE_BYTES,
    MAX_PLAYERS, MAX_SERVED_INPUT_BYTES, MAX_SERVED_PLAYERS, MessageEvent, MessageStats, NetMessages, PeerId,
    PeerQuality, PendingInput, PlayerChange, PlayerDrop, PlayerLink, Rollback, RollbackDesync, RollbackGame,
    RollbackStats, ServeOptions, SnapshotConfig, StateHash, StateSections, WebPeer,
};
#[cfg(feature = "steam")]
pub use ponko_net::{
    SteamClient, SteamLobby, SteamLobbyId, SteamLobbyVisibility, SteamUserId, steam_lobby_from_args,
    steam_wait_for_invite, unstable_steamworks,
};

pub(crate) use engine_world::{EngineWorld, load as load_join};
pub use game_rollback::GameRollback;
pub(crate) use game_rollback::{Runner, Session as RollbackSession};
pub use nearby::NearbyGame;
pub use players::{DEFAULT_PORT, HostChanged, HostOptions, NetPlayer, PlayerJoined, PlayerLeft, SpawnPlayer};
#[cfg(feature = "physics")]
pub use replicate::Mover2D;
#[cfg(feature = "physics3d")]
pub use replicate::Mover3D;
pub use replicate::{
    ClientStats, Corrected, DEFAULT_BUDGET, Fields, HostLeft, LevelStart, LevelStarted, LevelView, MAX_EVENT_BYTES,
    NetEvent, NetId, PeerStats, Quantize, RawEvent, RawField, RawType, Replica, Replicate, ReplicateField, Replicated,
    Replication, ReplicationRole, ResendStats, Shared, on_server, replicated_bits,
};
pub use service::{NetFeel, NetStatus, Networking};

pub mod parts {
    //! The pieces [`Replication`](super::Replication) is built from, for a game
    //! that writes its own protocol over [`NetMessages`](super::NetMessages).
    //!
    //! **Experimental**: these may change in any release (`STABILITY.md`). An
    //! ordinary game declares what to replicate and needs none of them; see
    //! [Parts for your own protocol](https://ponko.dev/guide/net-parts.html).
    //!
    //! | Part | For |
    //! |---|---|
    //! | [`SnapshotStream`], [`NetSnapshots`], [`ClockSync`] | Show remote entities a little in the past, smoothly |
    //! | [`Prediction`], [`InputQueue`], [`Smoothing`] | Move the player's own entity at once and correct it |
    //! | [`Interest`] | Send each peer only what is near it |
    //! | [`Authority`], [`UpdateStamp`], [`LatestWins`] | Who may change what, and which update is newer |

    #[cfg(feature = "3d")]
    pub use super::poses::NetPose;
    pub use ponko_net::parts::*;
}
