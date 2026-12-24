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
#[cfg(test)]
mod test_world;
pub use link::LinkQuality;
pub use messages::{Lane, MAX_MESSAGE_BYTES, MessageEvent, MessageStats, NetMessages, PeerId};
pub use quality::PeerQuality;

mod bind;
mod desync;
mod engine;
mod engine_world;
mod game_rollback;
mod gate;
mod interest;
mod join;
#[cfg(feature = "lobby")]
pub mod lobby;
mod lockstep;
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
pub(crate) use engine_world::{EngineWorld, load as load_join};
pub use game_rollback::GameRollback;
pub(crate) use game_rollback::{GameState, Runner, Session as RollbackSession};
pub use interest::{InterestConfig, InterestTier, MAX_INTEREST_TIERS};
pub use join::{JoinState, JoinStats};
pub use lockstep::{
    Desync, JoinProgress, Lockstep, LockstepState, LockstepStats, MAX_INPUT_BYTES, MAX_PLAYERS, PlayerChange,
};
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
