//! Game-owned byte messages over UDP, independently of deterministic lockstep.
//! Renet handles channels, acknowledgements, retransmission and fragmentation.
//! A connection can't be written into by others ([`identity`](crate::identity)),
//! but it isn't encrypted. Feature `steam` adds Steam relays;
//! browser clients connect over WebSocket (`accept_web`, `join_web`).

use std::collections::{BTreeMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use renet::{ChannelConfig, ConnectionConfig, RenetClient, SendType};
use serde::{Serialize, de::DeserializeOwned};

use super::identity::{self, Identity, ONE_TIME, OneTime, PROOF, PlayerKey, Seal, World};
use super::link::{Line, LinkQuality};
use ponko_base::error::{Error, ErrorKind};

/// First byte of the player list's messages on the internal reliable lane
/// (replication's are lower).
const FIRST_KIND: u8 = 0x40;
/// What another player or a server wrote, as it may be shown: one line of
/// printable characters, at most `limit`.
pub fn one_line(text: &str, limit: usize) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let shown: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| !hidden(c))
        .collect();
    let mut out = String::new();
    for word in shown.split(' ').filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.chars().take(limit).collect::<String>().trim_end().to_string()
}

/// Maximum application payload, in either lane (1 MiB).
/// ```
/// # use ponko_net::ponko;
/// assert_eq!(ponko::net::MAX_MESSAGE_BYTES, 1024 * 1024);
/// ```
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const CHANNEL_MEMORY: usize = 4 * MAX_MESSAGE_BYTES;
const HEADER: usize = 21;
/// Every version's packets start with `CRM` and the version's digit.
const MAGIC_FAMILY: &[u8; 3] = b"CRM";
/// Version 3: players show who they are, and datagrams are tagged.
const MAGIC: &[u8; 4] = b"CRM3";
const HELLO: u8 = 1;
const WELCOME: u8 = 2;
const DATA: u8 = 3;
const BYE: u8 = 4;
const FULL: u8 = 5;
const HEARTBEAT: u8 = 6;
/// A host's answer to a hello without a valid cookie: the cookie to echo,
/// its one-time key and the number of its world. It keeps nothing.
const CHALLENGE: u8 = 7;
/// A host's answer to a hello of another protocol version. Its layout
/// (family magic and the host's digit, kind, the client's nonce, zero) must
/// stay the same in every version, so that any client can read it.
const WRONG_VERSION: u8 = 8;
/// A cookie: the key period it was made in (`u32`), then the 128-bit tag.
pub(super) const COOKIE: usize = 20;
const HELLO_DATA: usize = COOKIE + ONE_TIME + PROOF;
/// Every hello has this size, the first one without a cookie too, so that
/// the challenge it can cause is never larger: a host can't be used to
/// amplify a flood towards a forged address.
#[cfg(test)]
const HELLO_BYTES: usize = HEADER + HELLO_DATA;
const CHALLENGE_DATA: usize = COOKIE + ONE_TIME + 16;
const _: () = assert!(
    CHALLENGE_DATA <= HELLO_DATA,
    "a challenge is never larger than its hello"
);
/// A connection silent for so long is given up when its player joins again.
const QUIET: Duration = Duration::from_secs(1);
/// One that is still heard from this long after another copy of the game
/// asked to join as the same player is somebody else's (a second window).
const STILL_THERE: Duration = Duration::from_millis(250);
/// Cookie keys change this often; the current and the previous key are
/// kept, so a cookie is good for 5 to 10 s.
const COOKIE_PERIOD: u64 = 5;
/// At most this many challenges, version refusals and goodbyes a second, all
/// strangers together, so that a host can't be made to flood one victim.
const STRANGER_ANSWERS_PER_SECOND: u32 = 256;
/// At most this many of them a second to one network (an IPv4 /24 or an
/// IPv6 /56), so that a flood from one network doesn't use up the answers
/// meant for joins from others.
const NETWORK_ANSWERS_PER_SECOND: u32 = 16;
/// Networks with a budget of their own at once. A network's entry is free
/// again one second after its last answer (its budget is full by then);
/// while every entry is in use, a new network has only the global budget.
const NETWORK_BUDGETS: usize = 64;
const INTERVAL: Duration = Duration::from_millis(100);
/// Datagrams read in one poll at most: this many, and as many again for each
/// peer. A client that sends in every one of its 60 frames has two waiting
/// when a server polls 30 times a second; after a stall there are more.
const READS: usize = 256;
const READS_PER_PEER: usize = 32;
/// Unread events from which a poll reports a backlog, and from which the
/// queue forgets sessions that came and went unread.
const EVENT_LIMIT: usize = 4096;
/// Unread messages one peer may have waiting, by number and by size, before
/// it is disconnected: enough for a full send budget on every lane.
const PEER_UNREAD: Unread = Unread {
    count: 4 * EVENT_LIMIT,
    bytes: 4 * CHANNEL_MEMORY,
};
/// The same for all peers together: past it, the peer with the most unread
/// goes.
const TOTAL_UNREAD: Unread = Unread {
    count: 64 * EVENT_LIMIT,
    bytes: 16 * CHANNEL_MEMORY,
};
/// Renet channels of the engine's internal lanes (replication).
const INTERNAL_RELIABLE: u8 = 3;
const INTERNAL_UNRELIABLE: u8 = 4;
/// Internal messages of one peer kept for the replication layer. Past it an
/// unreliable one is dropped, and a reliable one waits in the lane, which
/// ends the connection once it is full.
const INTERNAL_UNREAD: Unread = Unread {
    count: EVENT_LIMIT,
    bytes: CHANNEL_MEMORY,
};
/// The players a host remembers.
const KNOWN: usize = 1024;
/// Reliable messages of the replication layer that wait for one peer while its
/// lane is full. A peer further behind than that is given up.
const MAX_BACKLOG: usize = 64 * MAX_MESSAGE_BYTES;
/// While this much of the lane isn't acknowledged, the rest waits.
const ON_THE_WAY: usize = 256 * 1024;
const TOO_FAR_BEHIND: &str = "too far behind: too much waits to be sent to this peer";
/// Why a link this side ended is gone ([`NetMessages::disconnect`]).
const LEFT: &str = "disconnected locally";
/// Why a link that went silent is gone, here and in the goodbye a host sends
/// a client it gave up while the client goes on ([`NetMessages::receive`]).
const TIMED_OUT: &str = "peer timed out";
/// The goodbye of an endpoint that is gone as a whole. No reason a game gives
/// is this: those have no control characters.
const GONE: &str = "\u{1}gone";
const _: () = assert!(
    TIMED_OUT.len() <= super::quality::HEARTBEAT_BYTES,
    "the goodbye is never larger than the heartbeat it answers"
);
/// The most characters of a reason a goodbye carries.
const MAX_REASON: usize = 200;
const TOO_MANY_UNREAD: &str = "too many unread messages from this peer";

/// Delivery policy; ordering is independent in each direction and peer.
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::Lane;
/// assert_ne!(ponko::net::Lane::Reliable, ponko::net::Lane::Unreliable);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// Retransmitted until acknowledged, delivered exactly once in send order
    /// while the connection survives.
    /// ```
    /// # use ponko_net::ponko;
    /// let lane = ponko::net::Lane::Reliable;
    /// ```
    Reliable,
    /// Reliable delivery without ordering between messages.
    /// ```
    /// # use ponko_net::ponko;
    /// let lane = ponko::net::Lane::ReliableUnordered;
    /// ```
    ReliableUnordered,
    /// Never retransmitted; messages older than the newest delivered message
    /// are discarded. A fragmented message is lost if any fragment is lost.
    /// ```
    /// # use ponko_net::ponko;
    /// let lane = ponko::net::Lane::Unreliable;
    /// ```
    Unreliable,
}
impl Lane {
    fn channel(self) -> u8 {
        match self {
            Self::Reliable => 0,
            Self::Unreliable => 1,
            Self::ReliableUnordered => 2,
        }
    }
}

/// Opaque, session-local peer identifier. Clients address the host as `HOST`;
/// hosts obtain client identifiers from connection events. An
/// id never names another player; one who comes back has the id they had.
/// ```
/// # use ponko_net::ponko;
/// let host = ponko::net::PeerId::HOST;
/// assert_eq!(host, ponko::net::PeerId::HOST);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct PeerId(u64);
impl PeerId {
    /// Destination for a joining client's messages.
    /// ```
    /// # use ponko_net::ponko;
    /// let peer = ponko::net::PeerId::HOST;
    /// ```
    pub const HOST: Self = Self(0);

    /// The id as a number, for language bindings and logs.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::PeerId::HOST.to_bits(), 0);
    /// ```
    pub const fn to_bits(self) -> u64 {
        self.0
    }

    /// An id from [`to_bits`](Self::to_bits). Sending to one that never
    /// connected fails; it isn't unsafe.
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::PeerId;
    /// assert_eq!(ponko::net::PeerId::from_bits(0), ponko::net::PeerId::HOST);
    /// ```
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// Connection changes and owned application payloads. Drain events every poll;
/// a host that only replicates may leave them unread.
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::MessageEvent;
/// use ponko::net::PeerId;
/// assert!(matches!(ponko::net::MessageEvent::Connected(ponko::net::PeerId::HOST), ponko::net::MessageEvent::Connected(_)));
/// ```
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MessageEvent {
    /// A peer can now receive messages.
    /// ```
    /// # use ponko_net::ponko;
    /// let event = ponko::net::MessageEvent::Connected(ponko::net::PeerId::HOST);
    /// ```
    Connected(PeerId),
    /// A peer left, timed out, was refused, or violated protocol/channel limits.
    /// The reason is intended for diagnostics, not machine parsing.
    /// ```
    /// # use ponko_net::ponko;
    /// let event = ponko::net::MessageEvent::Disconnected(ponko::net::PeerId::HOST, "timeout".into());
    /// ```
    Disconnected(PeerId, String),
    /// One complete application message.
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let event = ponko::net::MessageEvent::Message { peer: ponko::net::PeerId::HOST, lane: ponko::net::Lane::Reliable, bytes: vec![1] };
    /// ```
    Message {
        /// Sender, as in `Connected`.
        /// ```
        /// # use ponko_net::ponko;
        /// # use ponko::prelude::*;
        /// let peer = ponko::net::PeerId::HOST;
        /// ```
        peer: PeerId,
        /// Delivery policy used by the sender.
        /// ```
        /// # use ponko_net::ponko;
        /// let lane = ponko::net::Lane::Reliable;
        /// ```
        lane: Lane,
        /// Complete payload, without transport or sequence headers.
        /// ```
        /// # use ponko_net::ponko;
        /// let bytes = vec![1u8, 2, 3];
        /// ```
        bytes: Vec<u8>,
    },
}
impl MessageEvent {
    /// Decode a JSON message sent with `send_serde`; `None` for other events
    /// or a payload that does not match `T`.
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let event = ponko::net::MessageEvent::Message { peer: ponko::net::PeerId::HOST, lane: ponko::net::Lane::Reliable, bytes: b"42".to_vec() };
    /// assert_eq!(event.decode::<u32>(), Some(42));
    /// ```
    pub fn decode<T: DeserializeOwned>(&self) -> Option<T> {
        match self {
            Self::Message { bytes, .. } => serde_json::from_slice(bytes).ok(),
            _ => None,
        }
    }
}

/// Cumulative transport counters, including handshake, heartbeat and resends.
/// ```
/// # use ponko_net::ponko;
/// assert_eq!(ponko::net::MessageStats::default().bytes_sent, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MessageStats {
    /// Successfully submitted datagrams (including simulated loss).
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().packets_sent, 0);
    /// ```
    pub packets_sent: u64,
    /// Submitted datagram bytes, including framing.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().bytes_sent, 0);
    /// ```
    pub bytes_sent: u64,
    /// Received datagrams, including ignored packets.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().packets_received, 0);
    /// ```
    pub packets_received: u64,
    /// Received datagram bytes.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().bytes_received, 0);
    /// ```
    pub bytes_received: u64,
    /// Polls that stopped before every waiting datagram was read, because
    /// more came than its clients should send: the rest waits for the next
    /// poll, and what the system can't keep until then is lost.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().full_polls, 0);
    /// ```
    pub full_polls: u64,
    /// Datagrams the socket or transport refused with an error, such as an
    /// address it can't reach. Each affects only the peer it was for.
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::MessageStats::default().send_errors, 0);
    /// ```
    pub send_errors: u64,
}

/// Messages waiting to be read: how many, and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Unread {
    count: usize,
    bytes: usize,
}
impl Unread {
    fn add(&mut self, bytes: usize) {
        self.count += 1;
        self.bytes += bytes;
    }
    fn take(&mut self, bytes: usize) {
        self.count = self.count.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(bytes);
    }
    /// Whether either number has reached `limit`'s.
    fn reached(self, limit: Unread) -> bool {
        self.count >= limit.count || self.bytes >= limit.bytes
    }
    /// How full it is, as a share of `PEER_UNREAD` (for comparing peers).
    fn share(self) -> f64 {
        (self.count as f64 / PEER_UNREAD.count as f64).max(self.bytes as f64 / PEER_UNREAD.bytes as f64)
    }
}

/// What a client answers a challenge with.
struct Joining {
    own: OneTime,
    host: [u8; ONE_TIME],
    hello: [u8; HELLO_DATA],
}

struct Link {
    addr: SocketAddr,
    client_nonce: u64,
    server_nonce: u64,
    connected: bool,
    last_seen: Duration,
    last_sent: Option<Duration>,
    renet: RenetClient,
    next_unreliable: u64,
    received_unreliable: Option<u64>,
    /// A joining client's side of the handshake, from the host's challenge on.
    joining: Option<Box<Joining>>,
    /// The keys the two ends agreed on.
    seal: Option<Seal>,
    /// A host's: who the player is in its world.
    who: Option<PlayerKey>,
    /// The tags of the last heartbeats sent, to know an answer to one.
    beats: [u64; 16],
    /// This peer's messages in the endpoint's `events`.
    unread: Unread,
    meter: super::quality::Meter,
    /// This peer's messages in the endpoint's `internal`.
    internal: Unread,
    /// Reliable internal messages that wait for room in the lane, in order,
    /// and their bytes.
    backlog: VecDeque<renet::Bytes>,
    backlog_bytes: usize,
}
impl Link {
    fn new(addr: SocketAddr, client_nonce: u64, server_nonce: u64, now: Duration) -> Self {
        let channels = vec![
            ChannelConfig {
                channel_id: 0,
                max_memory_usage_bytes: CHANNEL_MEMORY,
                send_type: SendType::ReliableOrdered { resend_time: INTERVAL },
            },
            ChannelConfig {
                channel_id: 2,
                max_memory_usage_bytes: CHANNEL_MEMORY,
                send_type: SendType::ReliableUnordered { resend_time: INTERVAL },
            },
            ChannelConfig {
                channel_id: 1,
                max_memory_usage_bytes: CHANNEL_MEMORY,
                send_type: SendType::Unreliable,
            },
            // The engine's own lanes for replication (`net::replicate`):
            // never seen by the game's `events()`. Empty lanes send nothing.
            ChannelConfig {
                channel_id: INTERNAL_RELIABLE,
                max_memory_usage_bytes: CHANNEL_MEMORY,
                send_type: SendType::ReliableOrdered { resend_time: INTERVAL },
            },
            ChannelConfig {
                channel_id: INTERNAL_UNRELIABLE,
                max_memory_usage_bytes: CHANNEL_MEMORY,
                send_type: SendType::Unreliable,
            },
        ];
        let mut renet = RenetClient::new(ConnectionConfig {
            // Unreliable messages must fit in one Renet update budget or Renet
            // discards them before fragmentation. Allow the full API limit.
            available_bytes_per_tick: (2 * MAX_MESSAGE_BYTES) as u64,
            server_channels_config: channels.clone(),
            client_channels_config: channels,
        });
        renet.set_connected();
        Self {
            addr,
            client_nonce,
            server_nonce,
            connected: server_nonce != 0,
            last_seen: now,
            last_sent: (server_nonce != 0).then_some(now),
            renet,
            next_unreliable: 0,
            received_unreliable: None,
            joining: None,
            seal: None,
            who: None,
            beats: [0; 16],
            unread: Unread::default(),
            meter: super::quality::Meter::default(),
            internal: Unread::default(),
            backlog: VecDeque::new(),
            backlog_bytes: 0,
        }
    }
    /// Moves what waits into the lane, a little at a time: all of a large
    /// event at once would crowd everything else off the connection.
    fn send_backlog(&mut self) {
        while let Some(message) = self.backlog.front() {
            let on_the_way = CHANNEL_MEMORY - self.renet.channel_available_memory(INTERNAL_RELIABLE);
            if on_the_way >= ON_THE_WAY || !self.renet.can_send_message(INTERNAL_RELIABLE, message.len()) {
                return;
            }
            self.backlog_bytes -= message.len();
            if let Some(message) = self.backlog.pop_front() {
                self.renet.send_message(INTERNAL_RELIABLE, message);
            }
        }
    }
}

/// The stateless address check of a UDP host (book/src/security.md,
/// "Forged hellos"). A hello without a valid cookie gets a challenge with
/// one and nothing else; the cookie is a keyed MAC over the client's
/// address and port, the protocol version, the client's nonce and the key
/// period, so the host keeps nothing per stranger and a cookie seen from
/// another address, or an old one, is worthless.
pub(super) struct Cookies {
    current: [u8; 16],
    previous: [u8; 16],
    /// The key period of `current`: protocol seconds / `COOKIE_PERIOD`.
    period: u64,
}
impl Cookies {
    pub(super) fn new() -> Self {
        Self {
            current: secret(),
            previous: secret(),
            period: 0,
        }
    }
    /// Moves to the key period of `now`: the current key becomes the
    /// previous one (or both are new after a longer gap).
    fn rotate(&mut self, now: Duration) {
        let period = now.as_secs() / COOKIE_PERIOD;
        if period == self.period {
            return;
        }
        self.previous = if period == self.period + 1 {
            self.current
        } else {
            secret()
        };
        self.current = secret();
        self.period = period;
    }
    fn tag(key: &[u8; 16], addr: SocketAddr, client_nonce: u64, period: u32) -> [u8; 16] {
        use siphasher::sip128::Hasher128;
        let mut mac = siphasher::sip128::SipHasher24::new_with_key(key);
        let ip = match addr.ip() {
            std::net::IpAddr::V4(ip) => ip.to_ipv6_mapped(),
            std::net::IpAddr::V6(ip) => ip,
        };
        mac.write(&[MAGIC[3]]);
        mac.write(&ip.octets());
        mac.write(&addr.port().to_le_bytes());
        mac.write(&client_nonce.to_le_bytes());
        mac.write(&period.to_le_bytes());
        mac.finish128().as_bytes()
    }
    pub(super) fn issue(&mut self, now: Duration, addr: SocketAddr, client_nonce: u64) -> [u8; COOKIE] {
        self.rotate(now);
        let period = self.period as u32;
        let mut cookie = [0; COOKIE];
        cookie[..4].copy_from_slice(&period.to_le_bytes());
        cookie[4..].copy_from_slice(&Self::tag(&self.current, addr, client_nonce, period));
        cookie
    }
    pub(super) fn check(&mut self, now: Duration, addr: SocketAddr, client_nonce: u64, cookie: &[u8; COOKIE]) -> bool {
        use subtle::ConstantTimeEq;
        self.rotate(now);
        let period = u32::from_le_bytes([cookie[0], cookie[1], cookie[2], cookie[3]]);
        let key = if u64::from(period) == self.period {
            &self.current
        } else if u64::from(period) + 1 == self.period {
            &self.previous
        } else {
            return false;
        };
        Self::tag(key, addr, client_nonce, period).ct_eq(&cookie[4..]).into()
    }
}
/// Token buckets for answers to strangers (book/src/security.md, "The
/// challenge budget"): one for all of them, and one per network in a
/// fixed table, so that a flood from one network can't use up the answers
/// meant for others. Nothing in it allocates or outlives a second. An
/// endpoint makes its budget (2.6 KB, boxed) when it first answers a
/// stranger: a client never does, and thousands of them in one process
/// (the lobby's load test) would otherwise carry one each.
pub(super) struct StrangerBudget {
    global: Bucket,
    networks: [(u64, Bucket); NETWORK_BUDGETS],
}
/// Time's worth of answers, refilled with protocol time up to one second.
#[derive(Clone, Copy)]
struct Bucket {
    allowance: Duration,
    at: Duration,
}
impl Bucket {
    const FULL: Self = Self {
        allowance: Duration::from_secs(1),
        at: Duration::ZERO,
    };
    fn refill(&mut self, now: Duration) {
        let since = now.saturating_sub(self.at);
        self.at = now;
        self.allowance = (self.allowance + since).min(Duration::from_secs(1));
    }
}
impl StrangerBudget {
    pub(super) fn new() -> Self {
        Self {
            global: Bucket::FULL,
            networks: [(0, Bucket::FULL); NETWORK_BUDGETS],
        }
    }
    /// The network of `addr`: its IPv4 /24 or IPv6 /56, tagged with the
    /// family; never zero (zero marks a free entry).
    fn network(addr: SocketAddr) -> u64 {
        match addr.ip().to_canonical() {
            std::net::IpAddr::V4(ip) => (u64::from(u32::from(ip) & 0xFFFF_FF00) << 8) | 4,
            std::net::IpAddr::V6(ip) => (((u128::from(ip) >> 64) as u64) & !0xFF) | 6,
        }
    }
    /// Whether an entry still holds anything: one that last answered a
    /// second or more ago has a full budget again, so it is free.
    fn live(entry: &(u64, Bucket), now: Duration) -> bool {
        entry.0 != 0 && now.saturating_sub(entry.1.at) < Duration::from_secs(1)
    }
    /// Takes one answer to `addr` from its network's budget and the global
    /// one, if both have it. Without a free entry for a new network, only
    /// the global budget counts.
    pub(super) fn take(&mut self, now: Duration, addr: SocketAddr) -> bool {
        let network = Self::network(addr);
        let entry = match self.networks.iter().position(|e| e.0 == network) {
            Some(i) => Some(i),
            None => self.networks.iter().position(|e| !Self::live(e, now)),
        };
        let network_cost = Duration::from_secs(1) / NETWORK_ANSWERS_PER_SECOND;
        if let Some(i) = entry {
            let (key, bucket) = &mut self.networks[i];
            if *key != network {
                *key = network;
                *bucket = Bucket::FULL;
            }
            bucket.refill(now);
            if bucket.allowance < network_cost {
                return false;
            }
        }
        let cost = Duration::from_secs(1) / STRANGER_ANSWERS_PER_SECOND;
        self.global.refill(now);
        if self.global.allowance < cost {
            return false;
        }
        self.global.allowance -= cost;
        if let Some(i) = entry {
            self.networks[i].1.allowance -= network_cost;
        }
        true
    }
    /// Whether `addr`'s network has no answer left, without taking one.
    fn is_spent(&mut self, now: Duration, addr: SocketAddr) -> bool {
        let network = Self::network(addr);
        let entry = self.networks.iter_mut().find(|e| e.0 == network);
        entry.is_some_and(|(_, bucket)| {
            bucket.refill(now);
            bucket.allowance < Duration::from_secs(1) / NETWORK_ANSWERS_PER_SECOND
        })
    }
    /// Networks with an entry in use at `now`.
    #[cfg(test)]
    fn live_networks(&self, now: Duration) -> usize {
        self.networks.iter().filter(|e| Self::live(e, now)).count()
    }
}

/// A cookie key: from the OS's secure random source where there is one.
pub fn secret() -> [u8; 16] {
    let mut key = [0; 16];
    #[cfg(any(unix, windows, target_arch = "wasm32"))]
    if getrandom::fill(&mut key).is_ok() {
        return key;
    }
    key[..8].copy_from_slice(&nonce().to_le_bytes());
    key[8..].copy_from_slice(&nonce().to_le_bytes());
    key
}
/// Datagrams waiting for an in-memory endpoint: sender, bytes, and the
/// time they may arrive (zero: at once).
type Inbox = VecDeque<(SocketAddr, Vec<u8>, Duration)>;

/// Packet boundary below the renet protocol and session handshake.
///
/// Implementations: the Steam relay (feature `steam`), WebRTC data channels
/// (feature `webrtc`) and the scripted transport used by the conformance
/// tests in `net/message_conformance.rs`, which also lists the contract each
/// transport has to keep.
pub trait PacketTransport: Send {
    fn send(&mut self, to: SocketAddr, bytes: &[u8]) -> io::Result<bool>;
    fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<(SocketAddr, usize)>>;
    /// Protocol time, before each poll's receives: for transports with
    /// timers of their own (WebRTC), so they follow `poll_elapsed`'s clock.
    fn advance(&mut self, _now: Duration) {}
    /// After each poll's sends: for transports that queue packets for a
    /// carrier of their own (the lobby relay), so they leave in this poll.
    fn flush(&mut self) {}
    /// A peer the carrier knows is gone, with why (the lobby relay: a
    /// member left the room), so the endpoint drops its link at once
    /// instead of after the silence timeout.
    fn departed(&mut self) -> Option<(SocketAddr, &'static str)> {
        None
    }
    /// Bytes a second the carrier takes from this endpoint, for all peers
    /// together, if it has a limit (the lobby relay).
    fn carries(&self) -> Option<u32> {
        None
    }
    /// The signaling peer behind a session address (WebRTC).
    #[cfg(feature = "webrtc")]
    fn signal_peer(&self, _addr: SocketAddr) -> Option<u64> {
        None
    }
    #[cfg(feature = "steam")]
    fn lobby(&self) -> Option<&super::SteamLobby> {
        None
    }
    /// The Steam user behind a client's host address (Steam).
    #[cfg(feature = "steam")]
    fn steam_host(&self) -> Option<super::SteamUserId> {
        None
    }
    /// The lobby connection under a relay endpoint.
    #[cfg(feature = "lobby")]
    fn relay_lobby(&mut self) -> Option<&mut super::lobby::LobbyClient> {
        None
    }
    /// The carrier says who hosts once the host is gone (the lobby relay).
    fn moves_host(&self) -> bool {
        false
    }
    /// Who hosts now, once after it changed.
    fn next_host(&mut self) -> Option<NextHost> {
        None
    }
}

/// Who hosts a session whose host is gone.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextHost {
    Me,
    At(SocketAddr),
}

/// How a client's link to its host ended.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostEnd {
    /// The host said it leaves, or its carrier does.
    Gone,
    /// Nothing came from it, or it heard nothing from here.
    Silent,
    /// It doesn't want this client, or this client left.
    Refused,
}

/// What a host knows that the next one needs.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Estate {
    pub world: World,
    pub known: Vec<(PlayerKey, PeerId)>,
    pub next_peer: u64,
    pub max_clients: usize,
}

enum Wire {
    Custom(Box<dyn PacketTransport>),
    Udp(UdpSocket),
    /// Between two others, for a moment ([`NetMessages::accept_web`]).
    #[cfg(not(target_arch = "wasm32"))]
    Closed,
    /// A UDP host that also takes browser clients over WebSocket.
    #[cfg(not(target_arch = "wasm32"))]
    UdpWeb(UdpSocket, Box<super::websocket::WebListener>, bool),
    /// A client's WebSocket to its host.
    Web(Box<super::websocket::WebClient>),
    Local {
        me: usize,
        inboxes: Arc<Mutex<Vec<Inbox>>>,
        drop_one_in: u32,
        link: LinkQuality,
        sent: u64,
        /// The endpoint's protocol time at its last poll.
        now: Duration,
    },
}
impl Wire {
    fn addr(&self) -> io::Result<SocketAddr> {
        match self {
            Self::Custom(_) => Err(io::Error::other("no UDP address")),
            Self::Udp(s) => s.local_addr(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Closed => Err(io::Error::other("no address")),
            #[cfg(not(target_arch = "wasm32"))]
            Self::UdpWeb(s, ..) => s.local_addr(),
            Self::Web(_) => Err(io::Error::other("no UDP address")),
            Self::Local { me, .. } => Ok(local_addr(*me)),
        }
    }
    fn send(&mut self, addr: SocketAddr, bytes: &[u8]) -> io::Result<bool> {
        match self {
            Self::Custom(t) => t.send(addr, bytes),
            Self::Udp(s) => udp_send(s, addr, bytes),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Closed => Ok(false),
            #[cfg(not(target_arch = "wasm32"))]
            Self::UdpWeb(s, web, _) => {
                if super::websocket::WebListener::owns(addr) {
                    Ok(web.send(addr, bytes))
                } else {
                    udp_send(s, addr, bytes)
                }
            }
            Self::Web(client) => Ok(client.send(bytes)),
            Self::Local {
                me,
                inboxes,
                drop_one_in,
                link,
                sent,
                now,
            } => {
                *sent += 1;
                if *drop_one_in != 0 && sent.is_multiple_of(u64::from(*drop_one_in)) {
                    return Ok(true);
                }
                let Some(due) = link.arrival(*me, *sent, *now) else {
                    return Ok(true);
                };
                // An endpoint also says goodbye while a panic unwinds.
                let mut queues = inboxes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(queue) = queues.get_mut(usize::from(addr.port() - 1))
                    && queue.len() < 4096
                {
                    queue.push_back((local_addr(*me), bytes.to_vec(), due));
                }
                Ok(true)
            }
        }
    }
    /// Whether a packet to `addr` would go at once, not behind older ones.
    fn has_room(&mut self, addr: SocketAddr) -> bool {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::UdpWeb(_, web, _) if super::websocket::WebListener::owns(addr) => web.has_room(addr),
            _ => {
                let _ = addr;
                true
            }
        }
    }
    fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<(SocketAddr, usize)>> {
        match self {
            Self::Custom(t) => t.recv(buf),
            Self::Udp(s) => udp_recv(s, buf),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Closed => Ok(None),
            #[cfg(not(target_arch = "wasm32"))]
            Self::UdpWeb(s, web, web_first) => {
                // Alternate, so neither side starves the other.
                *web_first = !*web_first;
                if *web_first && let Some(packet) = web.recv(buf) {
                    return Ok(Some(packet));
                }
                match udp_recv(s, buf)? {
                    Some(packet) => Ok(Some(packet)),
                    None => Ok(web.recv(buf)),
                }
            }
            Self::Web(client) => {
                // What arrived before the connection closed comes first.
                if let Some(n) = client.recv(buf) {
                    return Ok(Some((super::websocket::HOST, n)));
                }
                match client.take_error() {
                    Some(e) => Err(io::Error::new(io::ErrorKind::ConnectionAborted, e)),
                    None => Ok(None),
                }
            }
            Self::Local { me, inboxes, now, .. } => {
                // Reverse arrival intentionally exercises packet reordering:
                // the newest datagram that has arrived goes first.
                let mut queues = inboxes.lock().expect("loopback inbox");
                let queue = &mut queues[*me];
                Ok(queue
                    .iter()
                    .rposition(|&(_, _, due)| due <= *now)
                    .and_then(|i| queue.remove(i))
                    .map(|(addr, bytes, _)| {
                        buf[..bytes.len()].copy_from_slice(&bytes);
                        (addr, bytes.len())
                    }))
            }
        }
    }

    /// A peer whose connection the carrier knows is closed, and why.
    fn departed(&mut self) -> Option<(SocketAddr, &'static str)> {
        match self {
            Self::Custom(t) => t.departed(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::UdpWeb(_, web, _) => web.departed().map(|addr| (addr, "the connection closed")),
            Self::Web(client) => client
                .is_closed()
                .then_some((super::websocket::HOST, "the connection closed")),
            _ => None,
        }
    }
}
fn udp_send(s: &UdpSocket, addr: SocketAddr, bytes: &[u8]) -> io::Result<bool> {
    match s.send_to(bytes, addr) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(e) => Err(e),
    }
}
fn udp_recv(s: &UdpSocket, buf: &mut [u8]) -> io::Result<Option<(SocketAddr, usize)>> {
    // Windows reports an earlier send to a port nobody listens on (an ICMP
    // "port unreachable") as `ConnectionReset` on the next receive of an
    // unconnected UDP socket; other systems drop it. It is not an error of
    // this socket: a client whose server isn't up yet would otherwise get
    // an error from every poll. Skip those, a bounded number in a row so a
    // socket that only fails can't hold the game thread. The other errors
    // skipped are about one address or one datagram too: an earlier send
    // that came back refused or unreachable, or (Windows) a datagram larger
    // than the buffer, which other systems cut short.
    for _ in 0..UDP_RESET_SKIPS {
        match s.recv_from(buf) {
            Ok((n, addr)) => return Ok(Some((addr, n))),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) if concerns_one_datagram(&e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}
/// Whether a receive error is about one address or datagram, not the socket.
fn concerns_one_datagram(e: &io::Error) -> bool {
    // WSAEMSGSIZE, WSAENETRESET.
    let windows = cfg!(windows) && matches!(e.raw_os_error(), Some(10040 | 10052));
    windows
        || matches!(
            e.kind(),
            io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionRefused
                | io::ErrorKind::HostUnreachable
                | io::ErrorKind::NetworkUnreachable
        )
}
/// How many such errors in a row [`udp_recv`] skips in one call.
const UDP_RESET_SKIPS: usize = 64;
fn local_addr(index: usize) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], (index + 1) as u16))
}
/// A random number from the OS-seeded hasher, for session discriminators.
#[cfg(feature = "webrtc")]
pub(super) fn random_u64() -> u64 {
    nonce()
}
fn nonce() -> u64 {
    // In a browser RandomState begins the same for everybody.
    #[cfg(target_arch = "wasm32")]
    if let Ok(n) = getrandom::u64() {
        return n.max(1);
    }
    // RandomState seeds each hasher from OS randomness. This is a session
    // discriminator, not authentication or a cryptographic key.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u8(1);
    h.finish().max(1)
}
/// Whether `addr` is one of the local network or of this machine.
#[doc(hidden)]
pub fn is_near(addr: SocketAddr) -> bool {
    match addr.ip().to_canonical() {
        std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        std::net::IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}
fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::Invalid, message)
}

/// A game's own messages between its players: a chat, a lobby, a turn-based
/// game. One side [hosts](Self::host), the others [join](Self::join) and talk
/// to the host. What the bytes mean is up to the game.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::{Lane, MessageEvent, NetMessages};
///
/// // Both ends in one program, as a test has them.
/// let mut ends = NetMessages::loopback(2);
/// for _ in 0..10 {
///     ends.iter_mut().for_each(|end| end.poll().unwrap());
/// }
/// ends[0].send_to_all(Lane::Reliable, b"hello").unwrap();
/// for _ in 0..10 {
///     ends.iter_mut().for_each(|end| end.poll().unwrap());
/// }
/// let heard = ends[1].events().any(|event| matches!(event, MessageEvent::Message { bytes, .. } if bytes == b"hello"));
/// assert!(heard);
/// ```
///
/// Call [`poll`](Self::poll) and read [`events`](Self::events) every frame,
/// also while the game is paused: nothing happens in between, there is no
/// thread behind it. The queues have a limit, so an end that isn't read
/// doesn't fill the memory.
pub struct NetMessages {
    wire: Wire,
    hosting: bool,
    max_clients: usize,
    links: BTreeMap<PeerId, Link>,
    /// A host's clients by address, for every datagram that comes; some may
    /// be gone already ([`peer_at`](Self::peer_at)).
    by_addr: std::collections::HashMap<SocketAddr, PeerId>,
    next_peer: u64,
    now: Duration,
    last_poll: ponko_base::clock::Instant,
    has_polled: bool,
    /// Polled by a game on its own clock ([`game_clock`](Self::game_clock)):
    /// the game time of the last poll.
    game_clock: bool,
    game_polled: Option<f64>,
    timeout: Duration,
    events: VecDeque<MessageEvent>,
    /// The messages in `events`, of every peer.
    unread: Unread,
    /// The queue length at which `events` is next searched for sessions that
    /// came and went unread.
    forget_at: usize,
    /// The first error of this poll that concerns the endpoint or a
    /// connected peer, returned once every peer is served.
    failure: Option<io::Error>,
    /// Messages on the internal lanes, for the replication layer:
    /// (sender, reliable, payload).
    internal: VecDeque<(PeerId, bool, renet::Bytes)>,
    /// Why a client's link to its host ended.
    ended: Option<String>,
    end: HostEnd,
    /// Where a client's host is.
    host_at: Option<SocketAddr>,
    /// `ended` is the host's own words, for the player.
    host_said_why: bool,
    /// Messages of `ctx.net`'s player list, from the internal lane.
    session: VecDeque<(PeerId, renet::Bytes)>,
    /// A client's secret, made when it is needed unless it was given one.
    identity: Option<Identity>,
    /// The number of a host's world, which its players show a key of.
    world: World,
    /// The players a host has seen, the oldest first.
    known: VecDeque<(PlayerKey, PeerId)>,
    /// Who asks to join as a player who is there, and since when.
    doubles: Vec<(SocketAddr, u64, Duration)>,
    /// A host's one-time key, for all its clients.
    one_time: Option<Box<OneTime>>,
    stats: MessageStats,
    /// The connection played on purpose (`simulate_link`).
    line: Line,
    scratch: Vec<u8>,
    /// A host's address check.
    cookies: Option<Cookies>,
    /// Anybody can write any address on what arrives here (UDP), so answers
    /// to strangers are limited.
    open: bool,
    /// How many answers to strangers (challenges, version refusals) may
    /// still be sent, in all and per network. Only a host answers them, so
    /// only a host has one (2.6 KB, made with it): a client endpoint is a
    /// fraction of that.
    stranger_budget: Option<Box<StrangerBudget>>,
}
impl NetMessages {
    #[doc(hidden)]
    pub fn transported(transport: Box<dyn PacketTransport>, host: Option<SocketAddr>, max_clients: usize) -> Self {
        let mut net = Self::new(Wire::Custom(transport), host.is_none(), max_clients);
        if let Some(addr) = host {
            net.follow(addr);
        }
        net
    }
    #[cfg(feature = "steam")]
    pub(super) fn transport_peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        self.links.get(&peer).filter(|l| l.connected).map(|l| l.addr)
    }
    #[cfg(feature = "webrtc")]
    pub(super) fn transport_signal_peer(&self, peer: PeerId) -> Option<u64> {
        let link = self.links.get(&peer).filter(|l| l.connected)?;
        match &self.wire {
            Wire::Custom(t) => t.signal_peer(link.addr),
            _ => None,
        }
    }
    #[cfg(feature = "lobby")]
    pub(super) fn transport_relay_lobby(&mut self) -> Option<&mut super::lobby::LobbyClient> {
        match &mut self.wire {
            Wire::Custom(t) => t.relay_lobby(),
            _ => None,
        }
    }
    #[cfg(feature = "steam")]
    pub(super) fn transport_steam_host(&self) -> Option<super::SteamUserId> {
        match &self.wire {
            Wire::Custom(t) => t.steam_host(),
            _ => None,
        }
    }
    #[cfg(feature = "steam")]
    pub(super) fn transport_lobby(&self) -> Option<&super::SteamLobby> {
        match &self.wire {
            Wire::Custom(t) => t.lobby(),
            _ => None,
        }
    }
    fn new(wire: Wire, hosting: bool, max_clients: usize) -> Self {
        Self {
            wire,
            hosting,
            max_clients,
            links: BTreeMap::new(),
            by_addr: std::collections::HashMap::new(),
            next_peer: 1,
            now: Duration::ZERO,
            last_poll: ponko_base::clock::Instant::now(),
            has_polled: false,
            game_clock: false,
            game_polled: None,
            timeout: Duration::from_secs(10),
            events: VecDeque::new(),
            unread: Unread::default(),
            forget_at: EVENT_LIMIT,
            failure: None,
            internal: VecDeque::new(),
            ended: None,
            end: HostEnd::Refused,
            host_at: None,
            host_said_why: false,
            session: VecDeque::new(),
            identity: None,
            world: if hosting { secret() } else { [0; 16] },
            known: VecDeque::new(),
            doubles: Vec::new(),
            one_time: hosting.then(|| Box::new(OneTime::new())),
            stats: MessageStats::default(),
            line: Line::default(),
            scratch: Vec::with_capacity(1500),
            cookies: hosting.then(Cookies::new),
            open: false,
            stranger_budget: hosting.then(|| Box::new(StrangerBudget::new())),
        }
    }
    /// Bind a nonblocking UDP host. `max_clients` is 1..=1024, excluding host.
    /// Port zero chooses an available port.
    ///
    /// # Errors
    ///
    /// `Invalid` if `max_clients` is outside 1..=1024, or the error of
    /// binding or configuring the socket.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let host = ponko::net::NetMessages::host("127.0.0.1:0", 4).unwrap();
    /// ```
    pub fn host(addr: impl ToSocketAddrs, max_clients: usize) -> Result<Self, Error> {
        if !(1..=1024).contains(&max_clients) {
            return Err(invalid("max_clients must be 1..=1024"));
        }
        let socket = super::bind::udp(addr)?;
        let mut net = Self::new(Wire::Udp(socket), true, max_clients);
        net.open = true;
        Ok(net)
    }
    /// Start joining a UDP host. Poll both sides until `Connected` or
    /// `Disconnected`.
    ///
    /// # Errors
    ///
    /// `Invalid` if `addr` resolves to no address, or the error of
    /// resolving it or binding the local socket. They are returned at once;
    /// a host that never answers shows up later as `Disconnected`.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let client = ponko::net::NetMessages::join("127.0.0.1:7777").unwrap();
    /// ```
    pub fn join(addr: impl ToSocketAddrs) -> Result<Self, Error> {
        let addr = super::bind::resolve(addr)?[0];
        let bind = if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let socket = super::bind::udp(bind)?;
        let mut net = Self::new(Wire::Udp(socket), false, 1);
        net.follow(addr);
        Ok(net)
    }
    /// In-memory star topology: first endpoint hosts. Packets arrive newest
    /// first to exercise reordering.
    ///
    /// # Panics
    ///
    /// Unless `players` is 2..=1025.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::NetMessages::loopback(3).len(), 3);
    /// ```
    pub fn loopback(players: usize) -> Vec<Self> {
        Self::loopback_lossy(players, 0)
    }
    /// Like `loopback`, dropping every `drop_one_in`th outgoing datagram per
    /// endpoint (zero disables loss). A value of one drops all packets.
    ///
    /// # Panics
    ///
    /// Unless `players` is 2..=1025.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let nets = ponko::net::NetMessages::loopback_lossy(2, 5);
    /// assert_eq!(nets.len(), 2);
    /// ```
    pub fn loopback_lossy(players: usize, drop_one_in: u32) -> Vec<Self> {
        Self::loopback_on(players, drop_one_in, LinkQuality::new())
    }
    /// Like `loopback`, over a link that loses and delays datagrams as
    /// `link` says, the same ones on every run. The delays count on the
    /// endpoints' protocol clocks, from the sender's last poll to the
    /// receiver's: poll them together, every frame, as games do, and on
    /// game time ([`game_clock`](Self::game_clock)) for runs that repeat
    /// exactly.
    ///
    /// # Panics
    ///
    /// Unless `players` is 2..=1025.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::{LinkQuality, NetMessages};
    /// let link = LinkQuality::new().loss(0.05).jitter_ms(50.0);
    /// let nets = NetMessages::loopback_link(3, link);
    /// assert_eq!(nets.len(), 3);
    /// ```
    pub fn loopback_link(players: usize, link: LinkQuality) -> Vec<Self> {
        Self::loopback_on(players, 0, link)
    }
    fn loopback_on(players: usize, drop_one_in: u32, link: LinkQuality) -> Vec<Self> {
        assert!((2..=1025).contains(&players), "players must be 2..=1025");
        let inboxes = Arc::new(Mutex::new((0..players).map(|_| VecDeque::new()).collect()));
        (0..players)
            .map(|me| {
                let mut net = Self::new(
                    Wire::Local {
                        me,
                        inboxes: inboxes.clone(),
                        drop_one_in,
                        link,
                        sent: me as u64,
                        now: Duration::ZERO,
                    },
                    me == 0,
                    players - 1,
                );
                if me != 0 {
                    net.follow(local_addr(0));
                }
                net
            })
            .collect()
    }
    /// Set silence/connection timeout (default ten seconds).
    ///
    /// # Panics
    ///
    /// If `timeout` is zero.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let net = ponko::net::NetMessages::loopback(2).remove(0)
    ///     .timeout(std::time::Duration::from_secs(3));
    /// ```
    pub fn timeout(mut self, timeout: Duration) -> Self {
        assert!(!timeout.is_zero(), "timeout must be positive");
        self.timeout = timeout;
        self
    }
    /// When a game polls this endpoint (`Game::messages`),
    /// count the game's time instead of the wall clock: resends, timeouts
    /// and pacing follow the frames the game runs. A headless run goes as
    /// fast as it can, so on the wall clock it would see no time pass
    /// between frames; on the game clock it plays the same every time. For
    /// tests, bots and replays; real play keeps the wall clock (the
    /// default), so a slow frame doesn't slow the connection down.
    ///
    /// Polling it yourself ([`poll`](Self::poll)) still uses the wall clock.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let net = ponko::net::NetMessages::loopback(2).remove(0).game_clock();
    /// assert!(net.is_on_game_clock());
    /// ```
    #[must_use]
    pub fn game_clock(mut self) -> Self {
        self.game_clock = true;
        self
    }
    /// Whether a game polls this endpoint on its own clock
    /// ([`game_clock`](Self::game_clock)).
    /// ```
    /// # use ponko_net::ponko;
    /// assert!(!ponko::net::NetMessages::loopback(2)[0].is_on_game_clock());
    /// ```
    #[must_use]
    pub fn is_on_game_clock(&self) -> bool {
        self.game_clock
    }
    /// A game's poll, once a frame: on the wall clock, or on the game's
    /// (`game_time`, seconds) with [`game_clock`](Self::game_clock).
    #[doc(hidden)]
    pub fn poll_frame(&mut self, game_time: f64) -> Result<(), Error> {
        if !self.game_clock {
            return self.poll();
        }
        let step = self.game_polled.map_or(0.0, |t| (game_time - t).max(0.0));
        self.game_polled = Some(game_time);
        self.poll_elapsed(Duration::from_secs_f64(step))
    }
    /// Local UDP address (`None` for in-memory sessions).
    /// ```
    /// # use ponko_net::ponko;
    /// assert!(ponko::net::NetMessages::loopback(2)[0].local_addr().is_none());
    /// ```
    pub fn local_addr(&self) -> Option<SocketAddr> {
        match self.wire {
            Wire::Udp(_) => self.wire.addr().ok(),
            #[cfg(not(target_arch = "wasm32"))]
            Wire::UdpWeb(..) => self.wire.addr().ok(),
            _ => None,
        }
    }
    /// The address browser clients connect to, once
    /// [`accept_web`](Self::accept_web) opened it.
    /// ```
    /// # use ponko_net::ponko;
    /// let host = ponko::net::NetMessages::host("127.0.0.1:0", 4).unwrap().accept_web("127.0.0.1:0").unwrap();
    /// assert!(host.web_addr().unwrap().port() != 0);
    /// ```
    pub fn web_addr(&self) -> Option<SocketAddr> {
        match &self.wire {
            #[cfg(not(target_arch = "wasm32"))]
            Wire::UdpWeb(_, web, _) => web.local_addr().ok(),
            _ => None,
        }
    }
    /// Also lets browser clients in: they join over WebSocket on `addr` (TCP,
    /// such as `"0.0.0.0:7778"`; port 0 picks a free one, see
    /// [`web_addr`](Self::web_addr)) with [`join_web`](Self::join_web), next
    /// to UDP clients, within the same `max_clients`. Plain `ws://`; put a TLS
    /// proxy in front for pages served over `https://`. Unauthenticated, like
    /// UDP. A WebSocket delivers everything in order, so the unreliable lane
    /// arrives too, only no sooner than the reliable one.
    /// ```
    /// # use ponko_net::ponko;
    /// let host = ponko::net::NetMessages::host("127.0.0.1:0", 4).unwrap().accept_web("127.0.0.1:0").unwrap();
    /// ```
    /// # Errors
    /// `Invalid` unless this is a UDP host (or it already accepts
    /// browser clients); `Unsupported` in a browser; the socket's error if
    /// `addr` can't be bound.
    pub fn accept_web(mut self, addr: impl ToSocketAddrs) -> Result<Self, Error> {
        self.open_web(addr)?;
        Ok(self)
    }
    /// [`accept_web`](Self::accept_web) on an endpoint that stays as it was
    /// if the port can't be opened.
    #[doc(hidden)]
    pub fn open_web(&mut self, addr: impl ToSocketAddrs) -> Result<(), Error> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.hosting || !matches!(self.wire, Wire::Udp(_)) {
                return Err(invalid("only a UDP host accepts browser clients"));
            }
            let web = super::bind::web(addr)?;
            self.wire = match std::mem::replace(&mut self.wire, Wire::Closed) {
                Wire::Udp(socket) => Wire::UdpWeb(socket, Box::new(web), false),
                other => other,
            };
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = addr;
            Err(Error::new(ErrorKind::Unsupported, "a browser can't accept connections"))
        }
    }
    /// Start joining a host over WebSocket at `url`, such as
    /// `"ws://192.168.1.20:7778"` (its [`accept_web`](Self::accept_web)
    /// address): how a web build joins, as browsers can't open UDP sockets.
    /// Poll until `Connected` or `Disconnected`, as with [`join`](Self::join).
    /// A page served over `https://` needs `wss://`.
    /// ```
    /// # use ponko_net::ponko;
    /// let client = ponko::net::NetMessages::join_web("ws://127.0.0.1:7778").unwrap();
    /// ```
    /// # Errors
    /// `Invalid` for a URL that isn't `ws://` (or `wss://` in a browser)
    /// with a host; `Unsupported` for `wss://` on the desktop.
    pub fn join_web(url: &str) -> Result<Self, Error> {
        let client = super::websocket::WebClient::connect(url)?;
        let mut net = Self::new(Wire::Web(Box::new(client)), false, 1);
        net.links
            .insert(PeerId::HOST, Link::new(super::websocket::HOST, nonce(), 0, net.now));
        Ok(net)
    }
    /// Queue bytes for a connected peer. Returns `Network` for unknown or
    /// joining peers, `Invalid` above 1 MiB and `Limit` when the lane's
    /// 4 MiB send budget is exhausted. Reliable messages remain queued until acked.
    ///
    /// # Errors
    ///
    /// `Network` for an unknown or still joining peer, `Invalid`
    /// for more than 1 MiB (or an exhausted unreliable sequence), and
    /// `Limit` when the lane's 4 MiB send budget is full.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// assert!(nets[1].send(ponko::net::PeerId::HOST, ponko::net::Lane::Reliable, b"hi").is_err());
    /// ```
    pub fn send(&mut self, peer: PeerId, lane: Lane, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(invalid("message exceeds 1 MiB"));
        }
        let link = self
            .links
            .get_mut(&peer)
            .filter(|l| l.connected)
            .ok_or_else(|| Error::new(ErrorKind::Network, "peer is not connected"))?;
        let extra = if lane == Lane::Unreliable { 8 } else { 0 };
        if !link.renet.can_send_message(lane.channel(), bytes.len() + extra) {
            return Err(Error::new(ErrorKind::Limit, "message lane is full"));
        }
        let mut payload = Vec::with_capacity(bytes.len() + extra);
        if lane == Lane::Unreliable {
            payload.extend_from_slice(&link.next_unreliable.to_le_bytes());
            link.next_unreliable = link
                .next_unreliable
                .checked_add(1)
                .ok_or_else(|| invalid("sequence exhausted"))?;
        }
        payload.extend_from_slice(bytes);
        link.renet.send_message(lane.channel(), payload);
        Ok(())
    }
    /// Serialize JSON and queue it as bytes; the application may use
    /// `MessageEvent::decode` to receive it.
    ///
    /// # Errors
    ///
    /// The serialization error, or any error of [`send`](Self::send).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// let _ = nets[1].send_serde(ponko::net::PeerId::HOST, ponko::net::Lane::Reliable, &42u32);
    /// ```
    pub fn send_serde<T: Serialize>(&mut self, peer: PeerId, lane: Lane, value: &T) -> Result<(), Error> {
        let bytes = serde_json::to_vec(value)?;
        self.send(peer, lane, &bytes)
    }
    /// Queue a message for all connected peers. Stops on the first error;
    /// earlier peers may already have it. Hosts do not implicitly relay messages.
    ///
    /// # Errors
    ///
    /// `Invalid` for more than 1 MiB, or the first error of
    /// [`send`](Self::send) for a connected peer.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// ponko::net::NetMessages::loopback(2)[0].send_to_all(ponko::net::Lane::Reliable, b"hello").unwrap();
    /// ```
    pub fn send_to_all(&mut self, lane: Lane, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(invalid("message exceeds 1 MiB"));
        }
        // Temporarily moving links would complicate send; the small ID snapshot
        // allocates only when broadcasting, never during an idle poll.
        let peers: Vec<_> = self
            .links
            .iter()
            .filter(|(_, l)| l.connected)
            .map(|(&p, _)| p)
            .collect();
        for peer in peers {
            self.send(peer, lane, bytes)?;
        }
        Ok(())
    }
    /// Poll with elapsed wall time, once per game frame. It reads what arrived,
    /// up to 256 datagrams and 32 for each peer
    /// ([`MessageStats::full_polls`] counts when more waited). The clock starts at the first poll. Later
    /// gaps are bounded as in [`poll_elapsed`](Self::poll_elapsed).
    ///
    /// # Errors
    ///
    /// The first error of the socket, or of sending to one of the peers, and
    /// `Limit` while thousands of events wait unread: read
    /// [`events`](Self::events). Every peer was served all the same, so go
    /// on polling. Errors of answering a stranger are only counted
    /// ([`MessageStats::send_errors`]).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// nets[0].poll().unwrap();
    /// ```
    pub fn poll(&mut self) -> Result<(), Error> {
        let delta = self.last_poll.elapsed();
        self.poll_elapsed(delta)
    }
    /// Poll with an explicit elapsed duration for deterministic tests or a
    /// caller-owned clock. Do not mix with `poll` in one clock interval.
    ///
    /// The first poll starts the clock and ignores the elapsed duration. A
    /// joining endpoint attempts its first hello immediately. Each later poll
    /// advances protocol time by at most half the configured timeout (with a
    /// minimum step limit of one nanosecond). This gives a peer time to reply
    /// after a stalled frame. Silence still accumulates across polls, and
    /// incoming packets are processed before checking for timeouts.
    ///
    /// # Errors
    ///
    /// The errors of [`poll`](Self::poll).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// nets[0].poll_elapsed(std::time::Duration::from_millis(16)).unwrap();
    /// ```
    pub fn poll_elapsed(&mut self, elapsed: Duration) -> Result<(), Error> {
        self.last_poll = ponko_base::clock::Instant::now();
        let elapsed = if self.has_polled {
            elapsed.min((self.timeout / 2).max(Duration::from_nanos(1)))
        } else {
            self.has_polled = true;
            Duration::ZERO
        };
        let now = self.now.saturating_add(elapsed);
        let elapsed = now - self.now;
        self.now = now;
        for link in self.links.values_mut() {
            link.renet.update(elapsed);
        }
        if let Wire::Custom(t) = &mut self.wire {
            t.advance(self.now);
        }
        if let Wire::Local { now, .. } = &mut self.wire {
            *now = self.now;
        }
        let mut buf = [0u8; 1500];
        let mut reads = READS + READS_PER_PEER * self.links.len();
        loop {
            if reads == 0 {
                self.stats.full_polls += 1;
                break;
            }
            reads -= 1;
            let (addr, n) = match self.next_packet(&mut buf) {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(e) => {
                    // The peers are still served below.
                    self.failure.get_or_insert(e);
                    break;
                }
            };
            self.stats.packets_received += 1;
            self.stats.bytes_received += n as u64;
            self.receive(addr, &buf[..n]);
        }
        while let Some((addr, why)) = self.wire.departed() {
            let Some(peer) = self.peer_at(addr) else {
                if self.hosting {
                    continue;
                }
                break;
            };
            self.links.remove(&peer);
            self.lost(peer, why.into());
            self.end = HostEnd::Gone;
        }
        // Reuse the peer map allocation; remove expired links with retain after
        // collecting all work, without a per-frame peer snapshot.
        let mut links = std::mem::take(&mut self.links);
        for (&peer, link) in &mut links {
            self.serve(peer, link);
        }
        links.retain(|_, link| !link.renet.is_disconnected());
        self.links = links;
        if self.by_addr.len() > 2 * self.links.len() + 64 {
            let links = &self.links;
            self.by_addr
                .retain(|addr, peer| links.get(peer).is_some_and(|l| l.addr == *addr));
        }
        self.bound_unread();
        self.let_out(self.now);
        if let Wire::Custom(t) = &mut self.wire {
            t.flush();
        }
        if let Some(e) = self.failure.take() {
            return Err(Error::socket(e));
        }
        if self.events.len() >= EVENT_LIMIT || self.unread.bytes >= CHANNEL_MEMORY {
            return Err(Error::new(
                ErrorKind::Limit,
                "message events are not being read: read them every frame, \
                 a peer with too many unread messages is disconnected",
            ));
        }
        Ok(())
    }
    /// Plays a connection of `quality` between this endpoint and all its
    /// peers, both ways, from the next packet on.
    #[doc(hidden)]
    pub fn simulate_link(&mut self, quality: Option<LinkQuality>) {
        self.line.set(quality);
    }
    /// The next packet that arrived, at the end of the simulated line if
    /// there is one.
    fn next_packet(&mut self, buf: &mut [u8]) -> io::Result<Option<(SocketAddr, usize)>> {
        if !self.line.is_on() {
            return self.wire.recv(buf);
        }
        for _ in 0..256 {
            let Some((from, n)) = self.wire.recv(buf)? else { break };
            self.line.receive(self.now, from, &buf[..n]);
        }
        Ok(self.line.next_in(self.now).map(|(from, bytes)| {
            buf[..bytes.len()].copy_from_slice(&bytes);
            (from, bytes.len())
        }))
    }
    /// Really sends what leaves the simulated line by `now`.
    fn let_out(&mut self, now: Duration) {
        while let Some((to, bytes)) = self.line.next_out(now) {
            if let Err(e) = self.wire.send(to, &bytes) {
                self.failure.get_or_insert(e);
            }
        }
    }
    /// One peer's part of a poll: timeout, received messages, sends. A link
    /// it ends is marked disconnected, for the caller to remove.
    fn serve(&mut self, peer: PeerId, link: &mut Link) {
        if self.now.saturating_sub(link.last_seen) >= self.timeout {
            self.lost(peer, TIMED_OUT.into());
            self.end = HostEnd::Silent;
            link.renet.disconnect();
            return;
        }
        if let Some(reason) = link.renet.disconnect_reason() {
            self.lost(peer, reason.to_string());
            return;
        }
        if link.connected {
            link.send_backlog();
            let taken = if link.backlog_bytes > MAX_BACKLOG {
                Err(TOO_FAR_BEHIND)
            } else {
                self.take_messages(peer, link)
            };
            if let Err(why) = taken {
                self.transmit(link, BYE, &[]);
                link.renet.disconnect();
                self.lost(peer, why.into());
                return;
            }
            for packet in link.renet.get_packets_to_send() {
                // After a refusal the rest of this poll's packets would
                // likely meet the same: reliable ones are sent again later.
                if !self.transmit(link, DATA, &packet) {
                    break;
                }
            }
        }
        if link
            .last_sent
            .is_none_or(|sent| self.now.saturating_sub(sent) >= INTERVAL)
        {
            if link.connected {
                let beat = link.meter.heartbeat(self.now);
                self.transmit(link, HEARTBEAT, &beat);
            } else {
                let hello = link.joining.as_ref().map_or([0; HELLO_DATA], |j| j.hello);
                self.transmit(link, HELLO, &hello);
            }
            link.last_sent = Some(self.now);
        }
    }
    /// Moves what arrived from `peer` into the queues; the reason if it has
    /// to be disconnected for it.
    fn take_messages(&mut self, peer: PeerId, link: &mut Link) -> Result<(), &'static str> {
        for lane in [Lane::Reliable, Lane::ReliableUnordered, Lane::Unreliable] {
            while let Some(message) = link.renet.receive_message(lane.channel()) {
                let bytes = if lane == Lane::Unreliable {
                    let Some(seq) = message.get(..8) else { continue };
                    let seq = u64::from_le_bytes(seq.try_into().expect("sequence"));
                    if link.received_unreliable.is_some_and(|last| seq <= last) {
                        continue;
                    }
                    link.received_unreliable = Some(seq);
                    &message[8..]
                } else {
                    &message[..]
                };
                if bytes.len() > MAX_MESSAGE_BYTES {
                    return Err("message exceeds 1 MiB");
                }
                if link.unread.reached(PEER_UNREAD) {
                    self.forget_messages(peer);
                    return Err(TOO_MANY_UNREAD);
                }
                link.unread.add(bytes.len());
                self.unread.add(bytes.len());
                self.events.push_back(MessageEvent::Message {
                    peer,
                    lane,
                    bytes: bytes.to_vec(),
                });
            }
        }
        for (channel, reliable) in [(INTERNAL_RELIABLE, true), (INTERNAL_UNRELIABLE, false)] {
            while !(reliable && link.internal.reached(INTERNAL_UNREAD))
                && let Some(message) = link.renet.receive_message(channel)
            {
                if link.internal.reached(INTERNAL_UNREAD) {
                    continue;
                }
                link.internal.add(message.len());
                if reliable && message.first().is_some_and(|&kind| kind >= FIRST_KIND) {
                    self.session.push_back((peer, message));
                } else {
                    self.internal.push_back((peer, reliable, message));
                }
            }
        }
        Ok(())
    }
    /// Drops the unread messages of `peer`.
    fn forget_messages(&mut self, peer: PeerId) {
        self.forget_events(|e| matches!(e, MessageEvent::Message { peer: p, .. } if *p == peer));
    }
    /// Drops the events `gone` picks.
    fn forget_events(&mut self, gone: impl Fn(&MessageEvent) -> bool) {
        let unread = &mut self.unread;
        self.events.retain(|e| {
            let gone = gone(e);
            if gone && let MessageEvent::Message { bytes, .. } = e {
                unread.take(bytes.len());
            }
            !gone
        });
    }
    /// Keeps the unread events of an endpoint nobody reads bounded, however
    /// many peers come, go and send: sessions the game never heard of go
    /// whole, and past the limit for all peers the one with the most unread
    /// messages is disconnected.
    fn bound_unread(&mut self) {
        if self.events.len() >= self.forget_at {
            let unknown: std::collections::BTreeSet<PeerId> = self
                .events
                .iter()
                .filter_map(|e| match e {
                    MessageEvent::Connected(p) if !self.links.contains_key(p) => Some(*p),
                    _ => None,
                })
                .collect();
            if !unknown.is_empty() {
                self.forget_events(|e| {
                    let (MessageEvent::Connected(p)
                    | MessageEvent::Disconnected(p, _)
                    | MessageEvent::Message { peer: p, .. }) = e;
                    unknown.contains(p)
                });
            }
            // Searching again pays off once the queue has doubled.
            self.forget_at = (2 * self.events.len()).max(EVENT_LIMIT);
        }
        if self.unread.reached(TOTAL_UNREAD) {
            let gone: std::collections::BTreeSet<PeerId> = self
                .events
                .iter()
                .filter_map(|e| match e {
                    MessageEvent::Message { peer, .. } if !self.links.contains_key(peer) => Some(*peer),
                    _ => None,
                })
                .collect();
            self.forget_events(|e| matches!(e, MessageEvent::Message { peer, .. } if gone.contains(peer)));
        }
        while self.unread.reached(TOTAL_UNREAD) {
            let most = self
                .links
                .iter()
                .max_by(|a, b| a.1.unread.share().total_cmp(&b.1.unread.share()))
                .map(|(&p, _)| p);
            let Some((peer, mut link)) = most.and_then(|p| self.links.remove_entry(&p)) else {
                break;
            };
            self.transmit(&mut link, BYE, &[]);
            self.forget_messages(peer);
            self.lost(peer, TOO_MANY_UNREAD.into());
        }
    }
    /// Sends one datagram to a peer. An error is that peer's alone: it is
    /// counted, and the poll returns it once everyone is served. Whether
    /// the datagram was submitted (or lost without an error).
    fn transmit(&mut self, link: &mut Link, kind: u8, data: &[u8]) -> bool {
        link.meter.sent = link.meter.sent.wrapping_add(1);
        let tag = link.seal.map_or(0, |s| s.tag(self.hosting, kind, data));
        if kind == HEARTBEAT {
            link.beats.rotate_right(1);
            link.beats[0] = tag;
        }
        let sent = if kind == WELCOME {
            // The number of the link, which its keys are made with.
            self.send_raw(
                link.addr,
                kind,
                link.client_nonce,
                link.server_nonce,
                &tag.to_le_bytes(),
            )
        } else {
            self.send_raw(link.addr, kind, link.client_nonce, tag, data)
        };
        match sent {
            Ok(()) => true,
            Err(e) => {
                self.failure.get_or_insert(e);
                false
            }
        }
    }
    /// Answers an address without a connection. An error is counted and
    /// nothing more: whoever sent the hello must not reach the game with it.
    fn answer(&mut self, addr: SocketAddr, kind: u8, cn: u64, data: &[u8]) {
        let _ = self.send_raw(addr, kind, cn, 0, data);
    }
    /// Frames and sends one datagram without a link (answers to strangers
    /// use only the reused scratch buffer, no allocation).
    fn send_raw(&mut self, addr: SocketAddr, kind: u8, cn: u64, sn: u64, data: &[u8]) -> io::Result<()> {
        self.scratch.clear();
        self.scratch.extend_from_slice(MAGIC);
        self.scratch.push(kind);
        self.scratch.extend_from_slice(&cn.to_le_bytes());
        self.scratch.extend_from_slice(&sn.to_le_bytes());
        self.scratch.extend_from_slice(data);
        let sent = if self.line.is_on() {
            self.line.send(self.now, addr, &self.scratch);
            Ok(true)
        } else {
            self.wire.send(addr, &self.scratch)
        };
        match sent {
            Ok(true) => {
                self.stats.packets_sent += 1;
                self.stats.bytes_sent += self.scratch.len() as u64;
            }
            Ok(false) => {}
            Err(e) => {
                self.stats.send_errors += 1;
                return Err(e);
            }
        }
        Ok(())
    }
    /// Whether nothing vouches for `addr`: on a UDP host, for UDP addresses
    /// (browser clients come over a TCP connection, which proved theirs).
    fn is_unproven(&self, addr: SocketAddr) -> bool {
        let _ = addr;
        self.open
            && match &self.wire {
                #[cfg(not(target_arch = "wasm32"))]
                Wire::UdpWeb(..) => !super::websocket::WebListener::owns(addr),
                _ => true,
            }
    }
    /// How long this endpoint has been polled, on its own clock.
    #[doc(hidden)]
    pub fn clock(&self) -> Duration {
        self.now
    }
    /// Takes one answer to `addr`, a stranger, from the budgets, if they
    /// allow one (a host's; an endpoint that isn't one answers none).
    fn may_answer_stranger(&mut self, addr: SocketAddr) -> bool {
        let now = self.now;
        self.stranger_budget.as_mut().is_some_and(|b| b.take(now, addr))
    }
    /// The peer whose datagrams come from `addr`.
    fn peer_at(&self, addr: SocketAddr) -> Option<PeerId> {
        if !self.hosting {
            return self.links.iter().find(|(_, l)| l.addr == addr).map(|(&p, _)| p);
        }
        let peer = *self.by_addr.get(&addr)?;
        self.links.get(&peer).filter(|l| l.addr == addr).map(|_| peer)
    }

    fn receive(&mut self, addr: SocketAddr, data: &[u8]) {
        if data.len() < HEADER || &data[..3] != MAGIC_FAMILY {
            return;
        }
        let kind = data[4];
        let cn = u64::from_le_bytes(data[5..13].try_into().expect("nonce"));
        let sn = u64::from_le_bytes(data[13..21].try_into().expect("nonce"));
        if &data[..4] != MAGIC {
            return self.receive_other_version(addr, data[3], kind, cn);
        }
        if self.hosting && kind == HELLO && cn != 0 && sn == 0 {
            if let Ok(hello) = data[HEADER..].try_into() {
                self.receive_hello(addr, cn, hello);
            }
            return;
        }
        let Some(peer) = self.peer_at(addr) else {
            // A client this host gave up while the client stood still (or
            // from before the host started again) goes on as if it were
            // connected: it hears now that it isn't.
            if kind == HEARTBEAT && sn != 0 && data.len() >= HEADER + TIMED_OUT.len() && self.may_answer_stranger(addr)
            {
                let _ = self.send_raw(addr, BYE, cn, sn, TIMED_OUT.as_bytes());
            }
            return;
        };
        let Some(link) = self.links.get_mut(&peer).filter(|l| l.client_nonce == cn) else {
            return;
        };
        if !self.hosting && !link.connected && kind == CHALLENGE && sn == 0 {
            // Answered at once: one extra round trip, no more.
            let Some((cookie, rest)) = data[HEADER..].split_first_chunk::<COOKIE>() else {
                return;
            };
            let Some((host, world)) = rest.split_first_chunk::<ONE_TIME>() else {
                return;
            };
            let Ok(world) = World::try_from(world) else { return };
            let identity = *self.identity.get_or_insert_with(secret);
            let own = link.joining.take().map_or_else(OneTime::new, |j| j.own);
            let proof = identity::prove(&identity, &world, &[host, &own.public, &cn.to_le_bytes(), cookie]);
            let mut hello = [0; HELLO_DATA];
            hello[..COOKIE].copy_from_slice(cookie);
            hello[COOKIE..COOKIE + ONE_TIME].copy_from_slice(&own.public);
            hello[COOKIE + ONE_TIME..].copy_from_slice(&proof);
            link.joining = Some(Box::new(Joining {
                own,
                host: *host,
                hello,
            }));
            link.last_sent = Some(self.now);
            if let Err(e) = self.send_raw(addr, HELLO, cn, 0, &hello) {
                self.failure.get_or_insert(e);
            }
            return;
        }
        if !self.hosting && !link.connected && kind == FULL && sn == 0 {
            self.links.remove(&peer);
            self.lost(peer, "host is full".into());
            return;
        }
        if !self.hosting && !link.connected && kind == WELCOME && sn != 0 {
            let agreed = link
                .joining
                .as_ref()
                .and_then(|j| j.own.agree(&j.host, &[&cn.to_le_bytes(), &sn.to_le_bytes()]));
            let tag = data[HEADER..].try_into().map(u64::from_le_bytes);
            let Some(seal) = agreed.filter(|s| tag.is_ok_and(|t| s.opens(true, WELCOME, &[], t))) else {
                return;
            };
            link.seal = Some(seal);
            link.joining = None;
            link.server_nonce = sn;
            link.connected = true;
            link.last_seen = self.now;
            self.events.push_back(MessageEvent::Connected(peer));
            return;
        }
        if !matches!(kind, DATA | BYE | HEARTBEAT) {
            return;
        }
        let Some(seal) = &link.seal else { return };
        let payload = &data[HEADER..];
        // A host that gave us up, or started again, has no key: it repeats
        // the tag of a heartbeat it just got.
        let given_up = !self.hosting && kind == BYE && payload == TIMED_OUT.as_bytes() && link.beats.contains(&sn);
        if !given_up && !seal.opens(!self.hosting, kind, payload, sn) {
            return;
        }
        link.last_seen = self.now;
        link.meter.received = link.meter.received.wrapping_add(1);
        match kind {
            HEARTBEAT => link.meter.heard(self.now, &data[HEADER..]),
            DATA => link.renet.process_packet(&data[HEADER..]),
            BYE => {
                // What it said before it left arrives first.
                if let Some(mut link) = self.links.remove(&peer) {
                    let _ = self.take_messages(peer, &mut link);
                }
                let said = String::from_utf8_lossy(&data[HEADER..]);
                let gone = said == GONE;
                let said = one_line(&said, MAX_REASON);
                if said.is_empty() || gone {
                    self.lost(peer, "peer disconnected".into());
                    if gone {
                        self.end = HostEnd::Gone;
                    }
                } else if given_up {
                    self.lost(peer, said);
                    self.end = HostEnd::Silent;
                } else {
                    self.host_said_why = !self.hosting;
                    self.lost(peer, said);
                }
            }
            _ => {}
        }
    }
    /// A client asks to join: a challenge, or a connection for who answered
    /// one.
    fn receive_hello(&mut self, addr: SocketAddr, cn: u64, hello: &[u8; HELLO_DATA]) {
        let there = self.peer_at(addr);
        if let Some(peer) = there
            && self.links[&peer].client_nonce == cn
        {
            // The welcome got lost.
            if let Some(mut link) = self.links.remove(&peer) {
                link.last_seen = self.now;
                self.transmit(&mut link, WELCOME, &[]);
                self.links.insert(peer, link);
            }
            return;
        }
        let Some((cookie, rest)) = hello.split_first_chunk::<COOKIE>() else {
            return;
        };
        let Some((theirs, proof)) = rest.split_first_chunk::<ONE_TIME>() else {
            return;
        };
        let now = self.now;
        let good = self.cookies.as_mut().is_some_and(|c| c.check(now, addr, cn, cookie));
        if !good {
            return self.challenge(addr, cn);
        }
        if self.is_unproven(addr) && self.stranger_budget.as_mut().is_some_and(|b| b.is_spent(now, addr)) {
            return; // checking a proof takes a while: made-up ones are limited
        }
        let (Some(own), Ok(proof)) = (&self.one_time, proof.try_into()) else {
            return;
        };
        let connection: [&[u8]; 4] = [&own.public, theirs, &cn.to_le_bytes(), cookie];
        let Some(who) = identity::check(proof, &self.world, &connection) else {
            // Of the world before this one, perhaps.
            return self.challenge(addr, cn);
        };
        let nonce = nonce();
        let Some(seal) = own.agree(theirs, &[&cn.to_le_bytes(), &nonce.to_le_bytes()]) else {
            return;
        };
        if let Some(old) = there {
            // Another connection from the same address: the old one's program
            // is gone, or the player starts over.
            let link = &self.links[&old];
            if link.who != Some(who) && now.saturating_sub(link.last_seen) < QUIET {
                return;
            }
            self.links.remove(&old);
            self.lost(old, "joined again".into());
        }
        let mut known = self.known.iter().find(|k| k.0 == who).map(|k| k.1);
        if let Some(link) = known.and_then(|p| self.links.get(&p)) {
            // Back before the old connection was missed, or another copy of
            // the game with the same secret? The old connection tells.
            let last = link.last_seen;
            let since = match self.doubles.iter().find(|d| (d.0, d.1) == (addr, cn)) {
                Some(double) => double.2,
                None => {
                    self.doubles
                        .retain(|d| now.saturating_sub(d.2) < Duration::from_secs(5));
                    if self.doubles.len() < 16 {
                        self.doubles.push((addr, cn, now));
                    }
                    now
                }
            };
            if last >= since + STILL_THERE {
                known = None;
            } else if now.saturating_sub(last) < QUIET {
                return; // they ask again in a moment
            } else if let Some(peer) = known {
                self.links.remove(&peer);
                self.lost(peer, "joined again".into());
            }
        }
        if self.links.len() >= self.max_clients {
            // FULL uses the nonce the client already knows.
            self.answer(addr, FULL, cn, &[]);
            return;
        }
        self.doubles.retain(|d| (d.0, d.1) != (addr, cn));
        let peer = known.unwrap_or_else(|| {
            let peer = PeerId(self.next_peer);
            // One a nanosecond would take centuries to run out.
            self.next_peer += 1;
            peer
        });
        self.remember(who, peer);
        let mut link = Link::new(addr, cn, nonce, now);
        (link.seal, link.who) = (Some(seal), Some(who));
        self.transmit(&mut link, WELCOME, &[]);
        self.links.insert(peer, link);
        self.by_addr.insert(addr, peer);
        self.events.push_back(MessageEvent::Connected(peer));
    }
    /// Who `who` is here, unless somebody is already.
    fn remember(&mut self, who: PlayerKey, peer: PeerId) {
        if self.known.iter().any(|k| k.0 == who) {
            return;
        }
        if self.known.len() >= KNOWN {
            // Rather somebody who isn't there.
            let away = self.known.iter().position(|k| !self.links.contains_key(&k.1));
            self.known.remove(away.unwrap_or(0));
        }
        self.known.push_back((who, peer));
    }
    /// Answers a hello without a good cookie.
    fn challenge(&mut self, addr: SocketAddr, cn: u64) {
        if self.is_unproven(addr) && !self.may_answer_stranger(addr) {
            return;
        }
        let (Some(cookies), Some(own)) = (&mut self.cookies, &self.one_time) else {
            return;
        };
        let mut data = [0; CHALLENGE_DATA];
        data[..COOKIE].copy_from_slice(&cookies.issue(self.now, addr, cn));
        data[COOKIE..COOKIE + ONE_TIME].copy_from_slice(&own.public);
        data[COOKIE + ONE_TIME..].copy_from_slice(&self.world);
        self.answer(addr, CHALLENGE, cn, &data);
    }
    /// A datagram of another protocol version (`digit` after the family
    /// magic). A host answers a hello with one refusal no larger than it;
    /// a joining client takes a host's refusal as the end of the join.
    fn receive_other_version(&mut self, addr: SocketAddr, digit: u8, kind: u8, cn: u64) {
        if self.hosting {
            if kind == HELLO && cn != 0 && self.may_answer_stranger(addr) {
                self.answer(addr, WRONG_VERSION, cn, &[]);
            }
            return;
        }
        if kind != WRONG_VERSION {
            return;
        }
        let Some((&peer, _)) = self
            .links
            .iter()
            .find(|(_, l)| l.addr == addr && l.client_nonce == cn && !l.connected)
        else {
            return;
        };
        self.links.remove(&peer);
        let theirs = char::from(digit);
        let ours = char::from(MAGIC[3]);
        self.lost(
            peer,
            format!("version mismatch: the host speaks message protocol {theirs}, this endpoint {ours}"),
        );
    }
    /// Reports a peer's end, and remembers the host's for
    /// [`ended`](Self::ended).
    fn lost(&mut self, peer: PeerId, why: String) {
        if !self.hosting && peer == PeerId::HOST {
            self.ended = Some(why.clone());
            self.end = HostEnd::Refused;
        }
        self.events.push_back(MessageEvent::Disconnected(peer, why));
    }
    /// For a client whose link to its host ended: why, or `Some(None)` if it
    /// left itself. `None` while it joins or is connected.
    #[doc(hidden)]
    pub fn ended(&self) -> Option<Option<&str>> {
        let why = self.ended.as_deref()?;
        Some((why != LEFT).then_some(why))
    }
    /// How the link to the host ended, if it did.
    #[doc(hidden)]
    pub fn host_end(&self) -> Option<HostEnd> {
        self.ended.is_some().then_some(self.end)
    }
    /// Where a client's host is, or was.
    #[doc(hidden)]
    pub fn host_at(&self) -> Option<SocketAddr> {
        self.host_at
    }
    /// Client: joins the host at `addr`, over the socket or carrier it has.
    /// Unread events and messages of the host before it stay.
    #[doc(hidden)]
    pub fn follow(&mut self, addr: SocketAddr) {
        self.links.clear();
        self.ended = None;
        self.host_said_why = false;
        self.host_at = Some(addr);
        self.links.insert(PeerId::HOST, Link::new(addr, nonce(), 0, self.now));
    }
    /// Whether the carrier says who hosts next.
    #[doc(hidden)]
    pub fn moves_host(&self) -> bool {
        matches!(&self.wire, Wire::Custom(t) if t.moves_host())
    }
    /// Who hosts now, once after the carrier said so.
    #[doc(hidden)]
    pub fn next_host(&mut self) -> Option<NextHost> {
        match &mut self.wire {
            Wire::Custom(t) => t.next_host(),
            _ => None,
        }
    }
    /// Whether this client can host over the socket or carrier it has.
    #[doc(hidden)]
    pub fn can_host(&self) -> bool {
        match &self.wire {
            Wire::Udp(_) | Wire::Local { .. } => true,
            Wire::Custom(t) => t.moves_host(),
            _ => false,
        }
    }
    /// Host: where `peer` is, if that is an address of the local network (or
    /// this machine), which means something to others there.
    #[doc(hidden)]
    pub fn near(&self, peer: PeerId) -> Option<SocketAddr> {
        let addr = self.peer_addr(peer)?;
        let direct = match &self.wire {
            Wire::Udp(_) | Wire::Local { .. } => true,
            #[cfg(not(target_arch = "wasm32"))]
            Wire::UdpWeb(..) => !super::websocket::WebListener::owns(addr),
            _ => false,
        };
        (direct && is_near(addr)).then_some(addr)
    }
    /// Host: what the next one needs. Of the players who aren't there, only
    /// the last ones.
    #[doc(hidden)]
    pub fn estate(&self) -> Estate {
        let (there, mut known): (Vec<_>, Vec<_>) = self.known.iter().partition(|k| self.links.contains_key(&k.1));
        known.drain(..known.len().saturating_sub(64));
        known.extend(there);
        Estate {
            world: self.world,
            known,
            next_peer: self.next_peer,
            max_clients: self.max_clients,
        }
    }
    /// A client whose host is gone hosts itself, over the socket or carrier
    /// it has, and knows the players the last host knew.
    #[doc(hidden)]
    pub fn take_over(&mut self, estate: Estate) -> Result<(), Error> {
        if self.hosting || !self.can_host() {
            return Err(invalid("this endpoint can't host"));
        }
        self.links.clear();
        self.by_addr.clear();
        self.doubles.clear();
        self.internal.clear();
        self.session.clear();
        (self.ended, self.host_said_why, self.host_at) = (None, false, None);
        self.hosting = true;
        self.open = matches!(self.wire, Wire::Udp(_));
        self.max_clients = estate.max_clients.clamp(1, 1024);
        self.world = estate.world;
        self.known = estate.known.into_iter().take(KNOWN).collect();
        let newest = self.known.iter().map(|k| k.1.to_bits()).max().unwrap_or(0);
        self.next_peer = estate.next_peer.max(newest.saturating_add(1)).clamp(1, u64::MAX / 2);
        self.one_time = Some(Box::new(OneTime::new()));
        self.cookies = Some(Cookies::new());
        self.stranger_budget = Some(Box::new(StrangerBudget::new()));
        Ok(())
    }
    /// Whether [`ended`](Self::ended) is what the host wrote
    /// ([`disconnect_because`](Self::disconnect_because)).
    #[doc(hidden)]
    pub fn host_said_why(&self) -> bool {
        self.host_said_why
    }
    /// Takes the oldest event, if any: [`events`](Self::events) one at a time
    /// (dropping that iterator early discards the rest; this doesn't).
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::NetMessages;
    /// let mut peers = ponko::net::NetMessages::loopback(2);
    /// while let Some(event) = peers[0].next_event() { println!("{event:?}"); }
    /// ```
    pub fn next_event(&mut self) -> Option<MessageEvent> {
        let event = self.events.pop_front()?;
        if let MessageEvent::Message { peer, bytes, .. } = &event {
            self.unread.take(bytes.len());
            if let Some(link) = self.links.get_mut(peer) {
                link.unread.take(bytes.len());
            }
        }
        Some(event)
    }
    /// Drain pending events. Dropping the iterator discards its remaining
    /// events. Read them every frame: a peer that sends on while 16,384 of its
    /// messages, or 16 MiB, wait unread is disconnected and they are dropped.
    /// ```
    /// # use ponko_net::ponko;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// assert_eq!(nets[0].events().count(), 0);
    /// ```
    pub fn events(&mut self) -> impl Iterator<Item = MessageEvent> + '_ {
        self.unread = Unread::default();
        for link in self.links.values_mut() {
            link.unread = Unread::default();
        }
        self.events.drain(..)
    }
    /// Disconnect immediately and discard queued messages. Sends three best-effort
    /// notifications; if all are lost the remote reports a timeout. A local
    /// `Disconnected` event is queued even if the socket returns an error.
    ///
    /// # Errors
    ///
    /// `Network` for an unknown peer, or the socket's error while
    /// sending the notifications.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// nets[1].disconnect(ponko::net::PeerId::HOST).unwrap();
    /// ```
    pub fn disconnect(&mut self, peer: PeerId) -> Result<(), Error> {
        self.disconnect_because(peer, "")
    }
    /// [`disconnect`](Self::disconnect) with a reason, which arrives in the
    /// other side's [`Disconnected`](MessageEvent::Disconnected) event: a
    /// line for the player such as "The server restarts in a minute." Of a
    /// longer one the first 200 characters go. In a game with
    /// `replication`, `ctx.net.status()` of the player
    /// says it; `ctx.net.kick` is the same there.
    ///
    /// # Errors
    ///
    /// The errors of [`disconnect`](Self::disconnect).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::{MessageEvent, NetMessages, PeerId};
    /// use std::time::Duration;
    /// let mut nets = NetMessages::loopback(2);
    /// for _ in 0..40 {
    ///     nets.iter_mut().for_each(|n| n.poll_elapsed(Duration::from_millis(20)).unwrap());
    /// }
    /// let guest = nets[0].next_event();
    /// let Some(MessageEvent::Connected(guest)) = guest else { panic!() };
    /// nets[0].disconnect_because(guest, "See you tomorrow!").unwrap();
    /// nets[1].poll_elapsed(Duration::from_millis(20)).unwrap();
    /// let goodbye = MessageEvent::Disconnected(PeerId::HOST, "See you tomorrow!".into());
    /// assert!(nets[1].events().any(|e| e == goodbye));
    /// ```
    pub fn disconnect_because(&mut self, peer: PeerId, why: &str) -> Result<(), Error> {
        self.say_goodbye(peer, &one_line(why, MAX_REASON))
    }
    fn say_goodbye(&mut self, peer: PeerId, why: &str) -> Result<(), Error> {
        let link = self
            .links
            .remove(&peer)
            .ok_or_else(|| Error::new(ErrorKind::Network, "unknown peer"))?;
        self.lost(peer, LEFT.into());
        let tag = link.seal.map_or(0, |s| s.tag(self.hosting, BYE, why.as_bytes()));
        for _ in 0..3 {
            self.send_raw(link.addr, BYE, link.client_nonce, tag, why.as_bytes())
                .map_err(Error::socket)?;
        }
        Ok(())
    }
    /// Ends every connection and tells the peers, before the endpoint goes.
    fn close(&mut self) {
        let peers: Vec<PeerId> = self.links.keys().copied().collect();
        for peer in peers {
            let _ = self.say_goodbye(peer, GONE);
        }
        // Nobody polls it again: the goodbyes don't wait on a slow line.
        self.let_out(Duration::MAX);
        #[cfg(feature = "lobby")]
        if let Some(lobby) = self.transport_relay_lobby() {
            // The goodbyes go through the relay first.
            let _ = lobby.poll_elapsed(Duration::ZERO);
            let _ = lobby.leave_room();
            let _ = lobby.poll_elapsed(Duration::ZERO);
            let _ = lobby.disconnect();
        }
    }
    /// Cumulative datagram counters for this endpoint.
    /// ```
    /// # use ponko_net::ponko;
    /// let nets = ponko::net::NetMessages::loopback(2);
    /// assert_eq!(nets[0].stats().packets_sent, 0);
    /// ```
    pub fn stats(&self) -> MessageStats {
        self.stats
    }
    /// How many peers are connected now: clients for a host, the host (0 or
    /// 1) for a client.
    /// ```
    /// # use ponko_net::ponko;
    /// let mut nets = ponko::net::NetMessages::loopback(2);
    /// assert_eq!(nets[0].connected_peers(), 0);
    /// for _ in 0..40 {
    ///     nets.iter_mut().for_each(|n| n.poll_elapsed(std::time::Duration::from_millis(20)).unwrap());
    /// }
    /// assert_eq!((nets[0].connected_peers(), nets[1].connected_peers()), (1, 1));
    /// ```
    pub fn connected_peers(&self) -> usize {
        self.links.values().filter(|link| link.connected).count()
    }
    /// The address a connected peer's packets come from, for a server's
    /// own limits per address (`None` for an unknown or still joining
    /// peer). A browser peer of [`accept_web`](Self::accept_web) has an
    /// address of its own per connection, in a private IPv6 range, not the
    /// browser's; an in-memory peer has `127.0.0.1` and its index plus one
    /// as the port.
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::net::{NetMessages, PeerId};
    /// let mut nets = NetMessages::loopback(2);
    /// for _ in 0..40 {
    ///     nets.iter_mut().for_each(|n| n.poll_elapsed(std::time::Duration::from_millis(20)).unwrap());
    /// }
    /// let addr = nets[1].peer_addr(PeerId::HOST).unwrap();
    /// assert_eq!((addr.ip().to_string(), addr.port()), ("127.0.0.1".to_string(), 1));
    /// assert!(nets[1].peer_addr(PeerId::from_bits(9)).is_none());
    /// ```
    pub fn peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        self.links.get(&peer).filter(|l| l.connected).map(|l| l.addr)
    }

    /// Where a connected browser peer of [`accept_web`](Self::accept_web)
    /// comes from: its TCP address and the `X-Forwarded-For` header of its
    /// upgrade request, for a server behind a reverse proxy that limits per
    /// client ([`WebPeer::client_ip`](super::WebPeer::client_ip)). `None`
    /// for any other peer (UDP, in memory, unknown) and in a browser.
    /// ```
    /// # use ponko_net::ponko;
    /// let nets = ponko::net::NetMessages::loopback(2);
    /// assert!(nets[1].web_peer(ponko::net::PeerId::HOST).is_none());
    /// ```
    pub fn web_peer(&self, peer: PeerId) -> Option<super::WebPeer> {
        let addr = self.links.get(&peer).filter(|l| l.connected)?.addr;
        #[cfg(not(target_arch = "wasm32"))]
        if let Wire::UdpWeb(_, web, _) = &self.wire {
            return web.peer(addr);
        }
        let _ = addr;
        None
    }

    /// Whether this endpoint hosts (from [`host`](Self::host) or the first
    /// of [`loopback`](Self::loopback)) rather than joins.
    /// ```
    /// # use ponko_net::ponko;
    /// let nets = ponko::net::NetMessages::loopback(2);
    /// assert!(nets[0].is_host() && !nets[1].is_host());
    /// ```
    pub fn is_host(&self) -> bool {
        self.hosting
    }

    /// The most clients at once.
    #[doc(hidden)]
    pub fn max_clients(&self) -> usize {
        self.max_clients
    }

    #[doc(hidden)]
    pub fn is_connected(&self, peer: PeerId) -> bool {
        self.links.get(&peer).is_some_and(|l| l.connected)
    }

    /// The peers connected now, in id order.
    #[doc(hidden)]
    pub fn peer_ids(&self) -> impl Iterator<Item = PeerId> + '_ {
        self.links.iter().filter(|(_, l)| l.connected).map(|(&p, _)| p)
    }

    /// Queues `bytes` on an internal lane (the replication layer's). A
    /// reliable message waits when the lane is full; it arrives, or the
    /// connection ends.
    #[doc(hidden)]
    pub fn send_internal(&mut self, peer: PeerId, reliable: bool, bytes: impl Into<renet::Bytes>) -> Result<(), Error> {
        let bytes = bytes.into();
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(invalid("message exceeds 1 MiB"));
        }
        let link = self
            .links
            .get_mut(&peer)
            .filter(|l| l.connected)
            .ok_or_else(|| Error::new(ErrorKind::Network, "peer is not connected"))?;
        if reliable {
            link.backlog_bytes += bytes.len();
            link.backlog.push_back(bytes);
            link.send_backlog();
            return Ok(());
        }
        if !link.renet.can_send_message(INTERNAL_UNRELIABLE, bytes.len()) {
            return Err(Error::new(ErrorKind::Limit, "message lane is full"));
        }
        link.renet.send_message(INTERNAL_UNRELIABLE, bytes);
        Ok(())
    }

    /// The oldest message received on an internal lane: (sender, reliable, bytes).
    #[doc(hidden)]
    pub fn next_internal(&mut self) -> Option<(PeerId, bool, renet::Bytes)> {
        let message = self.internal.pop_front()?;
        if let Some(link) = self.links.get_mut(&message.0) {
            link.internal.take(message.2.len());
        }
        Some(message)
    }

    /// The oldest message for `ctx.net`'s player list.
    #[doc(hidden)]
    pub fn next_session(&mut self) -> Option<(PeerId, renet::Bytes)> {
        let message = self.session.pop_front()?;
        if let Some(link) = self.links.get_mut(&message.0) {
            link.internal.take(message.1.len());
        }
        Some(message)
    }

    /// Who this client is to its host, in every session of one run.
    /// Client: joins as the player with this secret, which isn't sent.
    #[doc(hidden)]
    pub fn identify(&mut self, identity: impl FnOnce() -> Identity) {
        self.identity.get_or_insert_with(identity);
    }

    /// Host: the number of the world that is played.
    #[doc(hidden)]
    pub fn world(&self) -> World {
        self.world
    }

    /// Host: another world is played. Who is there shows it a key
    /// ([`show_key`](Self::show_key)).
    #[doc(hidden)]
    pub fn set_world(&mut self, world: World) {
        if self.world != world {
            self.world = world;
            for link in self.links.values_mut() {
                link.who = None;
            }
        }
    }

    /// Host: who the player `peer` is in this world.
    #[doc(hidden)]
    pub fn who(&self, peer: PeerId) -> Option<PlayerKey> {
        self.links.get(&peer)?.who
    }

    /// Client: what shows `world` who this player is, over this connection.
    #[doc(hidden)]
    pub fn show_key(&self, world: &World) -> Option<[u8; PROOF]> {
        let seal = self.links.get(&PeerId::HOST)?.seal?;
        Some(identity::prove(self.identity.as_ref()?, world, &[&seal.name]))
    }

    /// Host: `peer` showed this world `proof`. Whether it is good.
    #[doc(hidden)]
    pub fn take_key(&mut self, peer: PeerId, proof: &[u8]) -> bool {
        let world = self.world;
        let Some(link) = self.links.get_mut(&peer).filter(|l| l.who.is_none()) else {
            return false;
        };
        let (Some(seal), Ok(proof)) = (&link.seal, proof.try_into()) else {
            return false;
        };
        let Some(who) = identity::check(proof, &world, &[&seal.name]) else {
            return false;
        };
        link.who = Some(who);
        self.remember(who, peer);
        true
    }

    /// Bytes a second the carrier takes for all peers together, if it has a
    /// limit.
    #[doc(hidden)]
    pub fn carries(&self) -> Option<u32> {
        match &self.wire {
            Wire::Custom(t) => t.carries(),
            _ => None,
        }
    }

    /// Whether the connection to `peer` took what was sent so far. If not, a
    /// state sent now would arrive after older ones, and newer ones exist by
    /// then.
    #[doc(hidden)]
    pub fn has_room(&mut self, peer: PeerId) -> bool {
        let addr = self.links.get(&peer).map(|l| l.addr);
        addr.is_none_or(|addr| self.wire.has_room(addr))
    }

    /// The connection a peer is on: another number once it came back.
    #[doc(hidden)]
    pub fn link_of(&self, peer: PeerId) -> Option<u64> {
        self.links.get(&peer).filter(|l| l.connected).map(|l| l.server_nonce)
    }

    /// How good the connection to a peer is: round trip, jitter and loss,
    /// over whatever it is connected with. `None` for the first moments and
    /// for an unknown peer.
    /// ```
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// fn ping(ctx: &mut Ctx) {
    ///     let Some(messages) = &ctx.net.messages else { return };
    ///     if let Some(quality) = messages.quality(ponko::net::PeerId::HOST) {
    ///         println!("{} ms, {:.0} % lost", quality.round_trip.as_millis(), quality.loss * 100.0);
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn quality(&self, peer: PeerId) -> Option<super::PeerQuality> {
        self.links.get(&peer)?.meter.quality()
    }

    /// The round trip to a peer, in milliseconds.
    #[doc(hidden)]
    pub fn ping_ms(&self, peer: PeerId) -> u32 {
        let ms = self.quality(peer).map(|q| q.round_trip.as_secs_f64() * 1000.0);
        ms.map_or(0, |ms| ms.round() as u32)
    }

    /// Queues `bytes` as an internal message from `peer`, as if it had
    /// arrived over the link (the replication fuzz target, `net/fuzz.rs`).
    #[doc(hidden)]
    pub fn fuzz_internal(&mut self, peer: PeerId, reliable: bool, bytes: &[u8]) {
        if self.internal.len() < INTERNAL_UNREAD.count {
            self.internal
                .push_back((peer, reliable, renet::Bytes::copy_from_slice(bytes)));
        }
    }
}

impl Drop for NetMessages {
    /// The peers hear at once that this side is gone (the game quit, the
    /// server stopped), as after [`disconnect`](Self::disconnect). It never
    /// waits; a peer that gets none of the goodbyes finds out by timeout.
    fn drop(&mut self) {
        self.close();
    }
}

/// Hooks for the fuzzing entry points in `net/fuzz.rs`.
#[cfg(any(test, fuzzing))]
impl NetMessages {
    /// The address of loopback endpoint `index`.
    pub(super) fn loopback_addr(index: usize) -> SocketAddr {
        local_addr(index)
    }

    /// Makes an in-memory host trust no address, as a UDP host does.
    pub(super) fn trust_no_address(mut self) -> Self {
        self.open = self.hosting;
        self
    }

    /// Takes `packet` as a datagram from `from`. With `header`, `packet`
    /// starts with a kind byte, and the magic and the nonces of the link
    /// to `from` (made-up ones when there is none) go around it.
    pub(super) fn fuzz_receive(&mut self, from: SocketAddr, packet: &[u8], header: bool) {
        if !header {
            self.receive(from, packet);
            return;
        }
        let (kind, rest) = packet.split_first().map_or((DATA, &[][..]), |(k, r)| (*k, r));
        let (cn, sn) = self.links.values().find(|l| l.addr == from).map_or((1, 0), |l| {
            let tag = l.seal.map_or(0, |s| s.tag(!self.hosting, kind, rest));
            (l.client_nonce, tag)
        });
        let mut datagram = Vec::with_capacity(HEADER + rest.len());
        datagram.extend_from_slice(MAGIC);
        datagram.push(kind);
        datagram.extend_from_slice(&cn.to_le_bytes());
        datagram.extend_from_slice(&sn.to_le_bytes());
        datagram.extend_from_slice(rest);
        self.receive(from, &datagram);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A send to a port nobody listens on comes back on Windows as a
    /// `ConnectionReset` from the next receive; the receive skips it and
    /// still delivers the datagram behind it.
    #[test]
    fn a_send_to_a_closed_port_does_not_fail_the_next_receive() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        // A port that was just free: bind one, note it, close it.
        let closed = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        socket.send_to(b"anyone?", closed).unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(b"hello", socket.local_addr().unwrap()).unwrap();
        let mut buf = [0u8; 64];
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let got = loop {
            match udp_recv(&socket, &mut buf) {
                Ok(Some((from, n))) => break (from, n),
                Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                other => panic!("no datagram, or an error: {other:?}"),
            }
        };
        assert_eq!(got, (sender.local_addr().unwrap(), 5));
        assert_eq!(&buf[..5], b"hello");
        // Nothing else waits, and the reset (if any) is gone.
        assert!(matches!(udp_recv(&socket, &mut buf), Ok(None)));
    }

    /// Datagrams 0..1000 from endpoint 1 to endpoint 0 of a loopback over
    /// `link`, one per 60 Hz frame; the numbers in the order they arrived.
    fn through(link: LinkQuality) -> Vec<u32> {
        let mut nets = NetMessages::loopback_link(2, link);
        let set_now = |net: &mut NetMessages, t: Duration| {
            if let Wire::Local { now, .. } = &mut net.wire {
                *now = t;
            }
        };
        let frame = Duration::from_micros(16_667);
        let mut got = Vec::new();
        let mut buf = [0u8; 1500];
        for i in 0..1100u32 {
            let t = frame * i;
            set_now(&mut nets[0], t);
            set_now(&mut nets[1], t);
            if i < 1000 {
                nets[1].wire.send(local_addr(0), &i.to_le_bytes()).unwrap();
            }
            while let Some((_, n)) = nets[0].wire.recv(&mut buf).unwrap() {
                got.push(u32::from_le_bytes(buf[..n].try_into().unwrap()));
            }
        }
        got
    }

    #[test]
    fn a_loopback_link_loses_and_reorders_the_same_datagrams_on_every_run() {
        let link = LinkQuality::new().loss(0.1).delay_ms(20.0).jitter_ms(50.0).seed(3);
        let got = through(link);
        assert_eq!(got, through(link), "the same seed, the same run");
        assert_ne!(got, through(link.seed(4)), "another seed, another run");
        // About a tenth lost, none twice.
        assert!((850..=950).contains(&got.len()), "{} of 1000 arrived", got.len());
        let mut sorted = got.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), got.len(), "each arrives once");
        // Up to three frames of jitter: many overtake an earlier one.
        let overtaken = got.windows(2).filter(|w| w[1] < w[0]).count();
        assert!(overtaken > 100, "{overtaken} arrived after a later one");
        // Negative control: a perfect link delivers all, in order (one a
        // frame, so the newest-first order within a poll never shows).
        assert_eq!(through(LinkQuality::new()), (0..1000).collect::<Vec<_>>());
    }

    #[test]
    #[should_panic(expected = "loss must be a share from 0.0 to 1.0")]
    fn a_loss_above_one_is_refused() {
        let _ = LinkQuality::new().loss(1.5);
    }

    #[test]
    fn first_wall_clock_poll_sends_hello_after_long_startup() {
        let mut client = NetMessages::loopback(2).remove(1);
        client.last_poll -= Duration::from_secs(30);

        client.poll().unwrap();

        assert_eq!(client.next_event(), None);
        assert_eq!(client.stats().packets_sent, 1, "first poll sends a hello");
    }

    #[test]
    fn first_explicit_poll_sends_hello_after_long_startup() {
        let mut nets = NetMessages::loopback(2);
        for net in nets.iter_mut().rev() {
            net.poll_elapsed(Duration::from_secs(30)).unwrap();
        }
        play(&mut nets, 2, Duration::ZERO);

        assert!(matches!(nets[0].next_event(), Some(MessageEvent::Connected(_))));
        assert_eq!(nets[1].next_event(), Some(MessageEvent::Connected(PeerId::HOST)));
    }

    /// The hello of a player with secret 7 who was given `cookie` by `host`.
    fn answer(host: &NetMessages, cn: u64, cookie: &[u8; COOKIE]) -> Vec<u8> {
        let own = OneTime::new();
        let theirs = &host.one_time.as_ref().unwrap().public;
        let proof = identity::prove(&[7; 16], &host.world, &[theirs, &own.public, &cn.to_le_bytes(), cookie]);
        let mut packet = hello(cn, cookie);
        packet.truncate(HEADER + COOKIE);
        packet.extend_from_slice(&own.public);
        packet.extend_from_slice(&proof);
        packet
    }

    /// The first hello of a client with nonce `cn`, with this `cookie`.
    fn hello(cn: u64, cookie: &[u8; COOKIE]) -> Vec<u8> {
        let mut packet = MAGIC.to_vec();
        packet.push(HELLO);
        packet.extend_from_slice(&cn.to_le_bytes());
        packet.extend_from_slice(&0u64.to_le_bytes());
        packet.extend_from_slice(cookie);
        packet.resize(HELLO_BYTES, 0);
        packet
    }

    /// A loopback host that checks cookies, polled once (its clock runs).
    fn cookie_host() -> NetMessages {
        let mut host = NetMessages::loopback(2).remove(0).trust_no_address();
        host.poll_elapsed(Duration::ZERO).unwrap();
        host
    }

    /// An address no loopback endpoint has: what it is sent goes nowhere.
    fn forged(i: u32) -> SocketAddr {
        SocketAddr::from((
            [10, (i >> 16) as u8, (i >> 8) as u8, i as u8],
            40_000 + (i % 1000) as u16,
        ))
    }

    #[test]
    fn forged_hellos_get_a_small_challenge_and_leave_no_state() {
        let mut host = cookie_host();
        let capacity = host.scratch.capacity();
        for i in 0..10_000u32 {
            let packet = hello(u64::from(i) + 1, &[0; COOKIE]);
            host.receive(forged(i), &packet);
            // Garbage in the cookie field is no better than none.
            host.receive(forged(i), &hello(u64::from(i) + 1, &[0xAB; COOKIE]));
        }
        assert!(host.links.is_empty(), "no connection slot for an unproven address");
        assert_eq!(host.next_event(), None);
        assert_eq!(host.scratch.capacity(), capacity, "answers reuse the scratch buffer");
        let stats = host.stats();
        assert_eq!(
            stats.packets_sent,
            u64::from(STRANGER_ANSWERS_PER_SECOND),
            "challenges are capped per second"
        );
        assert_eq!(stats.bytes_sent, stats.packets_sent * (HEADER + CHALLENGE_DATA) as u64);
        // The allowance refills with time.
        host.poll_elapsed(Duration::from_secs(1)).unwrap();
        host.receive(forged(1), &hello(2, &[0; COOKIE]));
        assert_eq!(host.stats().packets_sent, stats.packets_sent + 1);
    }

    #[test]
    fn short_hellos_get_no_challenge_from_a_cookie_host() {
        let mut host = cookie_host();
        let mut short = hello(7, &[0; COOKIE]);
        short.truncate(HELLO_BYTES - 1);
        host.receive(forged(1), &short);
        short.truncate(HEADER);
        host.receive(forged(1), &short);
        assert_eq!(
            host.stats().packets_sent,
            0,
            "an answer could outgrow an unpadded hello"
        );
        assert!(host.links.is_empty());
    }

    #[test]
    fn a_valid_cookie_opens_the_connection() {
        let mut host = cookie_host();
        let addr = forged(5);
        let cookie = host.cookies.as_mut().unwrap().issue(host.now, addr, 9);
        host.receive(addr, &answer(&host, 9, &cookie));
        assert!(matches!(host.next_event(), Some(MessageEvent::Connected(_))));
        assert_eq!(host.links.len(), 1);
    }

    #[test]
    fn a_cookie_replayed_from_another_address_is_refused() {
        let mut host = cookie_host();
        let cookie = host.cookies.as_mut().unwrap().issue(host.now, forged(5), 9);
        let mut other_port = forged(5);
        other_port.set_port(other_port.port() + 1);
        for addr in [forged(6), other_port] {
            host.receive(addr, &answer(&host, 9, &cookie));
        }
        // Another client nonce from the right address: a different connection attempt.
        host.receive(forged(5), &answer(&host, 10, &cookie));
        // A changed tag.
        let mut tampered = cookie;
        tampered[COOKIE - 1] ^= 1;
        host.receive(forged(5), &answer(&host, 9, &tampered));
        assert!(host.links.is_empty());
        assert_eq!(host.next_event(), None);
        assert_eq!(host.stats().packets_sent, 4, "each got a fresh challenge instead");
    }

    #[test]
    fn a_cookie_is_good_for_one_key_period_after_its_own_and_no_longer() {
        let addr = forged(5);
        // Still good 9.9 s later: made at the start of a period, used at
        // the end of the next.
        let mut host = cookie_host();
        host.poll_elapsed(Duration::from_secs(5)).unwrap();
        let cookie = host.cookies.as_mut().unwrap().issue(host.now, addr, 9);
        for _ in 0..2 {
            host.poll_elapsed(Duration::from_millis(4_950)).unwrap();
        }
        host.receive(addr, &answer(&host, 9, &cookie));
        assert_eq!(host.links.len(), 1, "a cookie from the previous period is good");

        // Expired after two key changes (at most 10 s).
        let mut host = cookie_host();
        let cookie = host.cookies.as_mut().unwrap().issue(host.now, addr, 9);
        for _ in 0..2 {
            host.poll_elapsed(Duration::from_secs(5)).unwrap();
        }
        host.receive(addr, &answer(&host, 9, &cookie));
        assert!(host.links.is_empty(), "an expired cookie is refused");
        assert_eq!(host.stats().packets_sent, 1, "and answered with a new challenge");
    }

    #[test]
    fn a_cookie_of_a_restarted_host_is_refused() {
        let mut first = cookie_host();
        let cookie = first.cookies.as_mut().unwrap().issue(first.now, forged(5), 9);
        let mut second = cookie_host();
        second.receive(forged(5), &answer(&second, 9, &cookie));
        assert!(second.links.is_empty(), "keys are made at start");
    }

    /// Client and host in turn, `dt` between two of their polls.
    fn play(nets: &mut [NetMessages], turns: usize, dt: Duration) {
        for _ in 0..turns {
            for net in nets.iter_mut().rev() {
                net.poll_elapsed(dt).unwrap();
            }
        }
    }

    #[test]
    fn a_player_who_starts_the_game_again_is_who_they_were() {
        let frame = Duration::from_millis(20);
        let mut nets = NetMessages::loopback(4);
        let (mut one, mut two, mut mo) = (nets.remove(1), nets.remove(1), nets.remove(1));
        one.identify(|| [7; 16]);
        two.identify(|| [7; 16]);
        mo.identify(|| [8; 16]);
        nets.push(one);
        play(&mut nets, 10, frame);
        assert_eq!(nets[0].next_event(), Some(MessageEvent::Connected(PeerId(1))));
        // The game crashes, and is started again before the host missed it.
        nets[1].links.clear();
        nets[1] = two;
        play(&mut nets, 40, frame);
        assert_eq!(nets[0].next_event(), None, "the old connection may still speak");
        play(&mut nets, 20, frame);
        let events: Vec<_> = nets[0].events().collect();
        let again = MessageEvent::Disconnected(PeerId(1), "joined again".into());
        assert_eq!(events, [again, MessageEvent::Connected(PeerId(1))]);
        // Somebody else is somebody else.
        nets.push(mo);
        play(&mut nets, 10, frame);
        assert_eq!(nets[0].next_event(), Some(MessageEvent::Connected(PeerId(2))));
    }

    #[test]
    fn two_games_with_one_secret_at_once_are_two_players() {
        let mut nets = NetMessages::loopback(3);
        let mut second = nets.remove(2);
        nets[1].identify(|| [7; 16]);
        second.identify(|| [7; 16]);
        play(&mut nets, 10, Duration::from_millis(20));
        nets.push(second);
        play(&mut nets, 30, Duration::from_millis(20));
        let events: Vec<_> = nets[0].events().collect();
        assert_eq!(events, [1, 2].map(|p| MessageEvent::Connected(PeerId(p))));
    }

    #[test]
    fn a_player_shows_a_new_world_who_they_are_over_the_same_connection() {
        let mut nets = NetMessages::loopback(2);
        nets[1].identify(|| [7; 16]);
        play(&mut nets, 5, Duration::ZERO);
        let first = nets[0].world();
        assert_eq!(nets[0].who(PeerId(1)), Some(identity::player_key(&[7; 16], &first)));
        nets[0].set_world([5; 16]);
        assert_eq!(nets[0].who(PeerId(1)), None);
        let old = nets[1].show_key(&first).unwrap();
        assert!(!nets[0].take_key(PeerId(1), &old), "a key for the world before");
        assert!(!nets[0].take_key(PeerId(1), &old[1..]));
        let key = nets[1].show_key(&[5; 16]).unwrap();
        assert!(nets[0].take_key(PeerId(1), &key));
        assert_eq!(nets[0].who(PeerId(1)), Some(identity::player_key(&[7; 16], &[5; 16])));
    }

    #[test]
    fn only_the_two_ends_of_a_link_can_write_on_it() {
        let mut nets = NetMessages::loopback(2);
        play(&mut nets, 5, Duration::ZERO);
        nets[0].events().for_each(drop);
        let link = &nets[0].links[&PeerId(1)];
        let (cn, sn) = (link.client_nonce, link.server_nonce);
        // Everything that ever travelled readable, and a goodbye.
        for tag in [0, sn, cn] {
            let mut bye = MAGIC.to_vec();
            bye.push(BYE);
            bye.extend_from_slice(&cn.to_le_bytes());
            bye.extend_from_slice(&tag.to_le_bytes());
            nets[0].receive(local_addr(1), &bye);
        }
        assert_eq!(nets[0].next_event(), None);
        assert_eq!(nets[0].connected_peers(), 1);
    }

    #[test]
    fn a_client_connects_in_one_extra_round_trip() {
        let mut nets = NetMessages::loopback(2);
        // Client hello, host challenge, client hello with the cookie, host
        // welcome, client connected.
        assert_eq!(hops_to_connect(&mut nets, 9), Some(5));
        assert_eq!(nets[1].next_event(), Some(MessageEvent::Connected(PeerId::HOST)));
        assert!(matches!(nets[0].next_event(), Some(MessageEvent::Connected(_))));
        assert_eq!((nets[0].stats().packets_sent, nets[1].stats().packets_sent), (2, 2));
    }

    /// Polls a host (`nets[0]`) and a joining client (`nets[1]`)
    /// in turn, protocol time standing still, for at most `limit` hops;
    /// returns the hops it took the client to connect.
    fn hops_to_connect(nets: &mut [NetMessages], limit: usize) -> Option<usize> {
        for (i, side) in [1, 0].into_iter().cycle().take(limit).enumerate() {
            nets[side].poll_elapsed(Duration::ZERO).unwrap();
            if nets[1].connected_peers() == 1 {
                return Some(i + 1);
            }
        }
        None
    }

    #[test]
    fn a_flood_from_one_network_leaves_challenges_for_joins_from_others() {
        let flood = |host: &mut NetMessages, addr: fn(u32) -> SocketAddr| {
            for i in 0..10_000u32 {
                host.receive(addr(i), &hello(u64::from(i) + 1, &[0; COOKIE]));
            }
        };
        // Every hello from one /24 (10.0.0.0/24), on many ports.
        let one_network = |i: u32| SocketAddr::from(([10, 0, 0, i as u8], 40_000 + (i % 1000) as u16));
        let mut nets = NetMessages::loopback(2);
        let mut host = nets.remove(0).trust_no_address();
        host.poll_elapsed(Duration::ZERO).unwrap();
        flood(&mut host, one_network);
        assert_eq!(
            host.stats().packets_sent,
            u64::from(NETWORK_ANSWERS_PER_SECOND),
            "the flooding network gets its own budget and no more"
        );
        nets.insert(0, host);
        // The client (127.0.0.1) connects in the usual five hops: hello,
        // challenge, hello with the cookie, welcome, connected.
        assert_eq!(hops_to_connect(&mut nets, 9), Some(5));

        // Negative control: a flood spread over many networks does use up
        // the global budget, and the same join then gets no challenge.
        let mut nets = NetMessages::loopback(2);
        let mut host = nets.remove(0).trust_no_address();
        host.poll_elapsed(Duration::ZERO).unwrap();
        flood(&mut host, forged);
        assert_eq!(host.stats().packets_sent, u64::from(STRANGER_ANSWERS_PER_SECOND));
        nets.insert(0, host);
        assert_eq!(hops_to_connect(&mut nets, 9), None);
    }

    #[test]
    fn the_network_budget_table_cannot_grow_and_forgets_within_a_second() {
        let mut host = cookie_host();
        // 10 000 hellos, each from a /24 of its own.
        for i in 0..10_000u32 {
            let addr = SocketAddr::from(([10, (i >> 8) as u8, i as u8, 1], 40_000));
            host.receive(addr, &hello(u64::from(i) + 1, &[0; COOKIE]));
            assert!(host.stranger_budget.as_ref().map_or(0, |b| b.live_networks(host.now)) <= NETWORK_BUDGETS);
        }
        assert_eq!(
            host.stranger_budget.as_ref().map_or(0, |b| b.live_networks(host.now)),
            NETWORK_BUDGETS
        );
        assert_eq!(
            host.stats().packets_sent,
            u64::from(STRANGER_ANSWERS_PER_SECOND),
            "networks without an entry still count against the global budget"
        );
        assert_eq!(
            std::mem::size_of::<StrangerBudget>(),
            std::mem::size_of::<Bucket>() + NETWORK_BUDGETS * std::mem::size_of::<(u64, Bucket)>(),
            "the table is inline, with nothing behind a pointer"
        );
        host.poll_elapsed(Duration::from_millis(999)).unwrap();
        assert_eq!(
            host.stranger_budget.as_ref().map_or(0, |b| b.live_networks(host.now)),
            NETWORK_BUDGETS
        );
        host.poll_elapsed(Duration::from_millis(1)).unwrap();
        assert_eq!(
            host.stranger_budget.as_ref().map_or(0, |b| b.live_networks(host.now)),
            0,
            "nothing outlives a second"
        );
    }

    /// Only a host, the one endpoint that answers strangers, holds the
    /// budget: its clients never have one, and an endpoint without it is a
    /// fraction of its size.
    #[test]
    fn only_a_host_holds_a_stranger_budget() {
        let mut nets = NetMessages::loopback(2);
        assert!(hops_to_connect(&mut nets, 9).is_some(), "the client connects");
        assert!(nets[0].stranger_budget.is_some(), "the host has its budget");
        assert!(
            nets[1..].iter().all(|n| n.stranger_budget.is_none()),
            "a client answers no stranger"
        );
        assert!(std::mem::size_of::<NetMessages>() < std::mem::size_of::<StrangerBudget>());
        let mut host = cookie_host();
        host.receive(SocketAddr::from(([10, 0, 0, 1], 40_000)), &hello(1, &[0; COOKIE]));
        assert_eq!(host.stats().packets_sent, 1, "a UDP host answers a stranger's hello");
    }

    #[test]
    fn networks_are_ipv4_slash_24_and_ipv6_slash_56() {
        let net = |s: &str| StrangerBudget::network(SocketAddr::new(s.parse().unwrap(), 1));
        assert_eq!(net("192.0.2.1"), net("192.0.2.254"));
        assert_ne!(net("192.0.2.1"), net("192.0.3.1"));
        assert_eq!(net("2001:db8:0:ff::1"), net("2001:db8:0:1::2"));
        assert_ne!(net("2001:db8:0:100::1"), net("2001:db8:0:ff::1"));
        assert_eq!(
            net("::ffff:192.0.2.9"),
            net("192.0.2.1"),
            "IPv4-mapped addresses are IPv4"
        );
        assert_ne!(net("::"), net("0.0.0.0"), "the families never share a network");
        assert_ne!(net("0.0.0.0"), 0, "zero marks a free entry");
    }

    #[test]
    fn a_hello_of_another_version_gets_one_refusal_no_larger_than_it() {
        let mut host = cookie_host();
        let mut old = b"CRM1".to_vec();
        old.push(HELLO);
        old.extend_from_slice(&3u64.to_le_bytes());
        old.extend_from_slice(&0u64.to_le_bytes());
        host.receive(forged(1), &old);
        assert!(host.links.is_empty());
        assert_eq!(host.stats().packets_sent, 1);
        assert_eq!(host.stats().bytes_sent, old.len() as u64);
        // Other kinds of another version get nothing; neither does a foreign magic.
        old[4] = DATA;
        host.receive(forged(1), &old);
        old[..4].copy_from_slice(b"XXXX");
        old[4] = HELLO;
        host.receive(forged(1), &old);
        assert_eq!(host.stats().packets_sent, 1);
    }

    #[test]
    fn a_joining_client_reports_a_hosts_version_refusal() {
        let mut client = NetMessages::loopback(2).remove(1);
        client.poll_elapsed(Duration::ZERO).unwrap();
        let cn = client.links[&PeerId::HOST].client_nonce;
        let mut refusal = b"CRM4".to_vec();
        refusal.push(WRONG_VERSION);
        refusal.extend_from_slice(&(cn + 1).to_le_bytes());
        refusal.extend_from_slice(&0u64.to_le_bytes());
        client.receive(local_addr(0), &refusal);
        assert_eq!(
            client.next_event(),
            None,
            "another connection attempt's refusal is ignored"
        );
        refusal[5..13].copy_from_slice(&cn.to_le_bytes());
        client.receive(local_addr(0), &refusal);
        match client.next_event() {
            Some(MessageEvent::Disconnected(PeerId::HOST, reason)) => {
                assert!(reason.starts_with("version mismatch"), "{reason}");
                assert!(reason.contains("protocol 4"), "{reason}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert!(client.links.is_empty());
    }

    #[test]
    fn one_long_poll_preserves_a_healthy_link_on_both_sides() {
        for side in [0, 1] {
            let mut nets = NetMessages::loopback(2);
            play(&mut nets, 2, INTERVAL);
            nets[1].poll_elapsed(Duration::ZERO).unwrap();
            assert!(matches!(nets[0].next_event(), Some(MessageEvent::Connected(_))));
            assert_eq!(nets[1].next_event(), Some(MessageEvent::Connected(PeerId::HOST)));

            // Leave the other endpoint unpolled, with no reply in flight.
            let net = &mut nets[side];
            net.poll_elapsed(Duration::MAX).unwrap();
            assert_eq!(net.next_event(), None);
            assert_eq!(net.connected_peers(), 1);
        }
    }
}
