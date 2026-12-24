//! A deterministic scripted network for the transport conformance tests of
//! both protocols: `net/message_conformance.rs` ([`NetMessages`](crate::net::NetMessages),
//! through `PacketTransport`) and `net/lockstep_conformance.rs`
//! ([`Lockstep`](crate::net::Lockstep), through `Transport`). No sockets, no threads, no
//! wall clock: a test advances `Network::tick` and decides what the network
//! does to each datagram.

use std::collections::BTreeMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use super::lockstep::Transport;
use super::messages::PacketTransport;

/// Largest datagram the protocol emits and the transports accept.
pub(super) const MTU: usize = 1500;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Datagram {
    pub(super) from: SocketAddr,
    pub(super) to: SocketAddr,
    pub(super) bytes: Vec<u8>,
    pub(super) due: u64,
}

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

/// Changes a datagram as it is sent.
pub(super) type Mangle = Box<dyn FnMut(&mut Vec<u8>) + Send>;

/// The scripted network shared by every endpoint of one test.
#[derive(Default)]
pub(super) struct Network {
    pub(super) tick: u64,
    pub(super) in_flight: Vec<Datagram>,
    /// Ticks between send and earliest delivery.
    pub(super) delay: u64,
    /// Per receiver: its line carries this many bytes a tick, and the rest
    /// waits; and the tick it is free.
    pub(super) narrow: BTreeMap<SocketAddr, (f64, f64)>,
    /// Drop every nth submitted datagram (zero: none).
    pub(super) drop_every: u64,
    /// Drop this many of every 1000 submitted datagrams, picked by a hash
    /// of their number (the same script loses the same ones).
    pub(super) loss_per_mille: u64,
    /// Extra ticks of delay, 0 to this many per datagram, picked by a hash
    /// of its number: datagrams overtake each other.
    pub(super) jitter: u64,
    /// Deliver each datagram twice.
    pub(super) duplicate: bool,
    /// Deliver the newest ready datagram first.
    pub(super) newest_first: bool,
    /// Drop every datagram (a cut link).
    pub(super) cut: bool,
    /// Drop every datagram from or to these endpoints (their links cut).
    pub(super) cut_off: std::collections::BTreeSet<SocketAddr>,
    /// Changes datagrams as they are sent (damage in transit).
    pub(super) mangle: Option<Mangle>,
    /// Per sender: refuse this many sends with `Ok(false)`.
    pub(super) refuse: BTreeMap<SocketAddr, u32>,
    /// Lockstep hosts check addresses, as over UDP.
    pub(super) unproven: bool,
    /// Every send to these addresses fails with `HostUnreachable`.
    pub(super) unreachable: std::collections::BTreeSet<SocketAddr>,
    /// Per sender / receiver: fail the next send / recv with this error kind.
    pub(super) fail_send: BTreeMap<SocketAddr, io::ErrorKind>,
    pub(super) fail_recv: BTreeMap<SocketAddr, io::ErrorKind>,
    /// Per endpoint: a failure the transport reports on its own (lockstep's
    /// `Transport::error`), once.
    pub(super) fail_transport: BTreeMap<SocketAddr, String>,
    /// Counters for assertions.
    pub(super) submitted: u64,
    pub(super) refused: u64,
    pub(super) largest: usize,
    /// Every submitted datagram, for copying real headers.
    pub(super) log: Vec<Datagram>,
}
impl Network {
    pub(super) fn inject(&mut self, from: SocketAddr, to: SocketAddr, bytes: Vec<u8>) {
        let due = self.tick;
        self.in_flight.push(Datagram { from, to, bytes, due });
    }
}

pub(super) type Shared = Arc<Mutex<Network>>;

pub(super) struct Port {
    pub(super) net: Shared,
    pub(super) me: SocketAddr,
}
impl PacketTransport for Port {
    fn send(&mut self, to: SocketAddr, bytes: &[u8]) -> io::Result<bool> {
        let mut n = self.net.lock().unwrap();
        if bytes.len() > MTU {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "datagram exceeds MTU"));
        }
        if let Some(kind) = n.fail_send.remove(&self.me) {
            return Err(io::Error::new(kind, "scripted send failure"));
        }
        if n.unreachable.contains(&to) {
            return Err(io::Error::new(
                io::ErrorKind::HostUnreachable,
                "scripted unreachable address",
            ));
        }
        if let Some(left) = n.refuse.get_mut(&self.me)
            && *left > 0
        {
            *left -= 1;
            n.refused += 1;
            return Ok(false);
        }
        n.submitted += 1;
        n.largest = n.largest.max(bytes.len());
        let roll = mix(n.submitted);
        let jitter = if n.jitter == 0 {
            0
        } else {
            (roll >> 32) % (n.jitter + 1)
        };
        let mut bytes = bytes.to_vec();
        if let Some(mangle) = &mut n.mangle {
            mangle(&mut bytes);
        }
        let tick = n.tick;
        let wait = n.narrow.get_mut(&to).map_or(0, |(carries, free)| {
            *free = free.max(tick as f64) + bytes.len() as f64 / *carries;
            *free as u64 - tick
        });
        let datagram = Datagram {
            from: self.me,
            to,
            bytes,
            due: n.tick + wait + n.delay + jitter,
        };
        n.log.push(datagram.clone());
        let lost = n.loss_per_mille != 0 && roll % 1000 < n.loss_per_mille;
        let cut_off = n.cut_off.contains(&self.me) || n.cut_off.contains(&to);
        if n.cut || cut_off || lost || (n.drop_every != 0 && n.submitted.is_multiple_of(n.drop_every)) {
            return Ok(true);
        }
        if n.duplicate {
            n.in_flight.push(datagram.clone());
        }
        n.in_flight.push(datagram);
        Ok(true)
    }
    fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<(SocketAddr, usize)>> {
        let mut n = self.net.lock().unwrap();
        if let Some(kind) = n.fail_recv.remove(&self.me) {
            return Err(io::Error::new(kind, "scripted recv failure"));
        }
        loop {
            let tick = n.tick;
            let mut ready = n
                .in_flight
                .iter()
                .enumerate()
                .filter(|(_, d)| d.to == self.me && d.due <= tick);
            let found = if n.newest_first {
                ready.next_back()
            } else {
                ready.next()
            };
            let Some(i) = found.map(|(i, _)| i) else {
                return Ok(None);
            };
            let d = n.in_flight.remove(i);
            // Contract: drop datagrams that don't fit, never truncate them.
            if d.bytes.len() > buf.len() || d.bytes.len() > MTU {
                continue;
            }
            buf[..d.bytes.len()].copy_from_slice(&d.bytes);
            return Ok(Some((d.from, d.bytes.len())));
        }
    }
}

/// Lockstep's view of the same port. Its sends are fire-and-forget, so a
/// refused or failed send is a lost packet; a failed receive is skipped,
/// as the UDP transport does.
impl Transport for Port {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        let _ = PacketTransport::send(self, to, data);
    }
    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        loop {
            match PacketTransport::recv(self, buf) {
                Ok(packet) => return packet,
                Err(_) => continue, // one-shot: the next call succeeds
            }
        }
    }
    fn local_addr(&self) -> SocketAddr {
        self.me
    }
    fn proves(&self, _addr: SocketAddr) -> bool {
        !self.net.lock().unwrap().unproven
    }
    fn error(&mut self) -> Option<String> {
        self.net.lock().unwrap().fail_transport.remove(&self.me)
    }
}

/// A fixed scramble of `n` (splitmix64): the scripted network's dice.
fn mix(n: u64) -> u64 {
    let mut z = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub(super) fn addr(i: usize) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, 1], 1000 + i as u16))
}

/// A port of `net` at `addr(i)`.
pub(super) fn port(net: &Shared, i: usize) -> Box<Port> {
    Box::new(Port {
        net: net.clone(),
        me: addr(i),
    })
}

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
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/releases");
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
