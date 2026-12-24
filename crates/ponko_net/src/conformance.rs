//! What the conformance tests share beyond the network: how their peers reach
//! each other, and the datagrams earlier releases sent.

use super::scripted::Network;

/// How the endpoints of a conformance test reach each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Via {
    /// Datagrams straight between peers (UDP's shape).
    Direct,
    /// Through an in-memory lobby relay server (`Lockstep::host_relay`,
    /// `Lockstep::join_relay`): every datagram crosses the scripted network
    /// twice, to the server and on, inside the lobby's own protocol.
    #[cfg(feature = "lobby")]
    Relay,
    /// Message protocol only: Steam lobbies with the Networking Messages
    /// carrier (`NetMessages::steam_host`), on a fake Steam whose packets
    /// cross the scripted network once, as directly.
    #[cfg(feature = "steam")]
    SteamMessages,
    /// Message protocol only: the Networking Sockets carrier
    /// (`NetMessages::steam_sockets_host`), connections accepted from lobby
    /// members, the same one hop.
    #[cfg(feature = "steam")]
    SteamSockets,
}

impl Via {
    /// Network crossings per one-way packet.
    pub(super) fn hops(self) -> u64 {
        match self {
            #[cfg(feature = "lobby")]
            Via::Relay => 2,
            _ => 1,
        }
    }
    /// Drop about one datagram in `n`. Directly, every `n`th: the protocol
    /// must survive the worst steady pattern. Through the relay, picked by
    /// the script's hash instead: the lobby protocol under the relay sends
    /// the same number of datagrams every step, so dropping every `n`th
    /// would cut one flow for good, which no real network does.
    pub(super) fn drop_one_in(self, network: &mut Network, n: u64) {
        match self {
            Via::Direct => network.drop_every = n,
            #[cfg(feature = "steam")]
            Via::SteamMessages | Via::SteamSockets => network.drop_every = n,
            #[cfg(feature = "lobby")]
            Via::Relay => network.loss_per_mille = 1000 / n,
        }
    }
}

/// Every way of reaching peers, for the tests that must hold on each.
#[cfg(feature = "lobby")]
pub(super) const EVERY_VIA: [Via; 2] = [Via::Direct, Via::Relay];
#[cfg(not(feature = "lobby"))]
pub(super) const EVERY_VIA: [Via; 1] = [Via::Direct];

/// Every way of reaching peers for the message protocol: [`EVERY_VIA`] and
/// the Steam carriers.
pub(super) const EVERY_MESSAGE_VIA: &[Via] = &[
    Via::Direct,
    #[cfg(feature = "lobby")]
    Via::Relay,
    #[cfg(feature = "steam")]
    Via::SteamMessages,
    #[cfg(feature = "steam")]
    Via::SteamSockets,
];

/// A datagram one release sent, recorded by `scripts/release-fixtures.py`
/// in `tests/fixtures/releases/<tag>/` (STABILITY.md, "After 1.0",
/// "Network protocols").
pub(super) struct ReleaseDatagram {
    /// The release's tag, such as `v0.2.0-rc.1`.
    pub(super) tag: String,
    /// The release's crate version, such as `0.2.0-rc.1`.
    pub(super) version: String,
    pub(super) bytes: Vec<u8>,
}

/// Every release's `file`, oldest first; releases that didn't record it are
/// left out. Fails when no release has it.
pub(super) fn release_datagrams(file: &str) -> Vec<ReleaseDatagram> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/releases");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .expect("tests/fixtures/releases exists")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('v')))
        .collect();
    dirs.sort();
    let found: Vec<ReleaseDatagram> = dirs
        .into_iter()
        .filter(|dir| dir.join(file).exists())
        .map(|dir| {
            let manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).expect("manifest.json"))
                    .expect("manifest.json is JSON");
            ReleaseDatagram {
                tag: dir.file_name().expect("a name").to_string_lossy().into_owned(),
                version: manifest["engine_version"].as_str().expect("engine_version").to_string(),
                bytes: std::fs::read(dir.join(file)).expect("the datagram"),
            }
        })
        .collect();
    assert!(!found.is_empty(), "no release recorded {file}");
    found
}

/// Whether two crate versions are of the same minor release line
/// (`0.2.0-rc.1` and `0.2.3`; `1.4.0` and `1.4.9`).
pub(super) fn same_minor(a: &str, b: &str) -> bool {
    let line = |v: &str| v.split(['.', '-']).take(2).map(str::to_string).collect::<Vec<_>>();
    line(a) == line(b)
}
