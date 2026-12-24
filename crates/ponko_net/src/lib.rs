#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]

mod bind;
mod desync;
mod engine;
mod gate;
mod identity;
mod interest;
mod join;
mod link;
#[cfg(feature = "lobby")]
pub mod lobby;
mod lockstep;
mod messages;
mod nearby;
pub mod parts;
mod prediction;
mod quality;
mod rollback;
#[cfg(feature = "webrtc")]
pub mod rtc;
#[cfg(all(feature = "webrtc", target_arch = "wasm32"))]
mod rtc_browser;
#[cfg(all(feature = "webrtc", not(target_arch = "wasm32")))]
mod rtc_native;
mod sequence;
mod served;
mod snapshots;
#[cfg(feature = "steam")]
mod steam_client;
#[cfg(feature = "steam")]
mod steam_messages;
#[cfg(feature = "steam")]
mod steam_transport;
#[cfg(any(feature = "lobby", feature = "webrtc"))]
pub mod stun;
#[cfg(all(feature = "webrtc", not(target_arch = "wasm32")))]
mod turn;
mod websocket;
#[cfg(target_arch = "wasm32")]
mod websocket_browser;

#[cfg(test)]
mod conformance;
#[cfg(any(test, fuzzing))]
#[doc(hidden)]
pub mod fuzz;
#[cfg(test)]
mod lockstep_conformance;
#[cfg(test)]
mod message_conformance;
#[cfg(all(test, feature = "webrtc", not(target_arch = "wasm32")))]
mod rtc_tests;
#[doc(hidden)]
pub mod scripted;
#[cfg(test)]
mod test_world;

pub use desync::{StateHash, StateSections};
pub use interest::{InterestConfig, InterestTier, MAX_INTEREST_TIERS};
pub use join::{JoinState, JoinStats};
pub use link::LinkQuality;
pub use lockstep::{
    Desync, JoinProgress, Lockstep, LockstepState, LockstepStats, MAX_INPUT_BYTES, MAX_PLAYERS, PlayerChange,
};
pub use messages::{Lane, MAX_MESSAGE_BYTES, MessageEvent, MessageStats, NetMessages, PeerId};
pub use quality::PeerQuality;
pub use rollback::{Advance, Rollback, RollbackDesync, RollbackGame, RollbackStats};
pub use served::{
    DropReason, MAX_SERVED_INPUT_BYTES, MAX_SERVED_PLAYERS, PendingInput, PlayerDrop, PlayerLink, ServeOptions,
};
pub use snapshots::{Interpolate, SnapshotConfig};
#[cfg(feature = "steam")]
pub use steam_client::{SteamClient, SteamLobbyId, SteamUserId};
#[cfg(feature = "steam")]
pub use steam_messages::{SteamLobby, SteamLobbyVisibility};
#[cfg(feature = "steam")]
pub use steam_transport::{steam_lobby_from_args, steam_wait_for_invite};
pub use websocket::WebPeer;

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

/// What the engine drives these sessions with. Not part of the API.
#[doc(hidden)]
pub mod internal {
    pub use crate::engine::{Engine, HashParts, Pending, Work, WorldCopy};
    pub use crate::identity::{Identity, PROOF, PlayerKey, World, player_key};
    pub use crate::join::{Arrival, Payload};
    #[cfg(feature = "lobby")]
    pub use crate::lobby::in_a_browser as lobby_in_a_browser;
    pub use crate::messages::{Estate, HostEnd, NextHost, is_near, one_line, secret};
    pub mod nearby {
        pub use crate::nearby::{Finder, Host, Offer, game_number};
    }
    pub use crate::snapshots::turn;
}

/// What the examples in this crate's documentation name: they are written as
/// a game has it, `ponko::net::...`.
#[doc(hidden)]
pub mod ponko {
    pub use ponko_base::{d2, d3, error};
    pub mod net {
        pub use crate::*;
    }
    pub mod prelude {
        pub use ponko_base::prelude::*;
        pub use ponko_ecs::World;

        /// As much of the engine's as the examples use, so they read as in a
        /// game.
        pub struct Ctx {
            pub world: World,
            pub net: Networking,
        }
        pub struct Networking {
            pub lockstep: crate::Lockstep,
            pub messages: Option<crate::NetMessages>,
        }
    }
}
