//! The desktop side of the WebRTC transport (`rtc.rs`): str0m connections,
//! all on one nonblocking UDP socket, polled from the game thread.
//!
//! str0m is sans-IO: it never reads a clock or a socket itself. This agent
//! feeds it the packets the socket received and the protocol time of
//! `NetMessages::poll_elapsed` (as instants after the agent's start), and
//! sends what it asks to. So the same code runs over a real socket and, in
//! the tests, over an in-memory network on a simulated clock.
//!
//! NAT traversal: the socket's own address is the host candidate; a STUN
//! binding request to each configured server finds the address a NAT maps
//! the socket to, offered as a server-reflexive candidate. ICE then tries
//! every pair, which punches holes through both NATs when they map a socket
//! to the same address for every destination (most home routers). Two peers
//! behind strict (symmetric) NATs can't punch through: with a TURN server
//! configured, each allocates a relayed address there (`turn.rs`), offered
//! as a relayed candidate, the last pair ICE tries. Its packets go to and
//! come from the TURN server on the same socket.
//!
//! A host may wait a long time for a player, and a NAT forgets an address
//! nothing is sent from: the STUN servers are asked again every
//! [`KEEPALIVE`], which keeps the address, and finds a new one.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, ChannelId, Reliability};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

use super::rtc::{CHANNEL_LABEL, RtcConfig, Signal};
use super::stun;
use super::turn::{KEEPALIVE, TurnClient, TurnEvent};

/// Datagrams one advance reads at most.
const READS: usize = 1024;
/// Channel messages waiting for the session at most; more are dropped
/// (the message protocol resends what matters).
const INBOX: usize = 4096;
/// The largest data channel message passed up: the message protocol's
/// datagrams are at most 1500 bytes.
const MAX_MESSAGE: usize = 1500;
/// STUN requests per server: the first at once, then after 250 ms, 500 ms,
/// 1 s and 2 s.
const STUN_TRIES: u32 = 5;

/// What the agent sends and receives on: the UDP socket, or the tests'
/// in-memory network.
pub(super) trait Socket: Send {
    fn send_to(&mut self, bytes: &[u8], to: SocketAddr) -> io::Result<()>;
    /// `Ok(None)` when nothing is waiting.
    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>>;
}

impl Socket for UdpSocket {
    fn send_to(&mut self, bytes: &[u8], to: SocketAddr) -> io::Result<()> {
        UdpSocket::send_to(self, bytes, to).map(|_| ())
    }
    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>> {
        // Windows reports an earlier send to a closed port (a candidate
        // that isn't there) as `ConnectionReset` on the next receive; skip
        // those, as the message endpoints' UDP receive does.
        for _ in 0..64 {
            match UdpSocket::recv_from(self, buf) {
                Ok(got) => return Ok(Some(got)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

struct StunQuery {
    server: SocketAddr,
    transaction: [u8; 12],
    sent: u32,
    next: Duration,
    /// The address it said we have.
    mapped: Option<SocketAddr>,
}

impl StunQuery {
    /// Asks anew at `at`.
    fn again(&mut self, at: Duration) {
        self.transaction = transaction();
        self.sent = 0;
        self.next = at;
    }
}

struct Peer {
    rtc: Rtc,
    channel: Option<ChannelId>,
    pending: Option<SdpPendingOffer>,
    open: bool,
    closed: bool,
}

/// Every WebRTC connection of one endpoint.
pub(crate) struct Agent {
    socket: Box<dyn Socket>,
    /// The host candidate: what the socket's packets come from.
    base: SocketAddr,
    /// Candidates every connection offers: the host one, then reflexive ones.
    local: Vec<Candidate>,
    stun: Vec<StunQuery>,
    peers: BTreeMap<u64, Peer>,
    provider: Arc<str0m::crypto::CryptoProvider>,
    cert: str0m::config::DtlsCert,
    epoch: Instant,
    now: Duration,
    signals: VecDeque<(u64, Signal)>,
    inbox: VecDeque<(u64, Vec<u8>)>,
    /// One allocation per TURN server.
    turn: Vec<TurnClient>,
    /// Offer relayed candidates only.
    relay_only: bool,
    /// Datagrams for a TURN server, reused.
    turn_out: Vec<Vec<u8>>,
    /// TURN allocations that failed, for `poll` to report.
    errors: VecDeque<String>,
}

impl Agent {
    /// Binds the UDP socket of `config` and resolves its STUN servers.
    pub(crate) fn new(config: &RtcConfig) -> io::Result<Self> {
        let socket = UdpSocket::bind(config.bind)?;
        socket.set_nonblocking(true)?;
        let local = socket.local_addr()?;
        let ip = match config.host_addrs.first() {
            Some(&ip) => ip,
            None if local.ip().is_unspecified() => primary_ip(local.is_ipv4()),
            None => local.ip(),
        };
        let mut servers = Vec::new();
        for url in config.stun_urls() {
            servers.extend(resolve_stun(url, ip.is_ipv4())?);
        }
        let mut turn = Vec::new();
        for (url, username, credential) in config.turn_servers() {
            for addr in resolve_turn(url, ip.is_ipv4())? {
                turn.push((addr, username.to_owned(), credential.to_owned()));
            }
        }
        Ok(
            Self::with_socket(Box::new(socket), SocketAddr::new(ip, local.port()), &servers)?
                .with_turn(&turn, config.relay_only),
        )
    }

    /// Adds TURN servers (address, user name, password); with
    /// `relay_only`, the relayed candidates are the only ones offered.
    pub(super) fn with_turn(mut self, servers: &[(SocketAddr, String, String)], relay_only: bool) -> Self {
        self.turn = servers
            .iter()
            .map(|(addr, user, password)| TurnClient::new(*addr, user, password))
            .collect();
        self.relay_only = relay_only;
        if relay_only {
            self.local.clear();
            self.stun.clear();
        }
        self
    }

    /// An agent on `socket`, whose packets come from `base`, asking the STUN
    /// servers at `stun_servers`.
    pub(super) fn with_socket(
        socket: Box<dyn Socket>,
        base: SocketAddr,
        stun_servers: &[SocketAddr],
    ) -> io::Result<Self> {
        let provider = str0m::crypto::from_feature_flags();
        let cert = provider
            .dtls_provider
            .generate_certificate()
            .ok_or_else(|| io::Error::other("could not make a DTLS certificate"))?;
        let host = Candidate::host(base, "udp")
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("{base}: {e}")))?;
        let stun = stun_servers
            .iter()
            .map(|&server| StunQuery {
                server,
                transaction: transaction(),
                sent: 0,
                next: Duration::ZERO,
                mapped: None,
            })
            .collect();
        Ok(Self {
            socket,
            base,
            local: vec![host],
            stun,
            peers: BTreeMap::new(),
            provider: Arc::new(provider),
            cert,
            epoch: Instant::now(),
            now: Duration::ZERO,
            signals: VecDeque::new(),
            inbox: VecDeque::new(),
            turn: Vec::new(),
            relay_only: false,
            turn_out: Vec::new(),
            errors: VecDeque::new(),
        })
    }

    fn instant(&self) -> Instant {
        self.epoch + self.now
    }

    /// A connection with every local candidate added.
    fn new_peer(&mut self) -> Peer {
        let rtc = Rtc::builder()
            .clear_codecs()
            .set_crypto_provider(self.provider.clone())
            .set_dtls_cert(self.cert.clone())
            .build(self.instant());
        let mut peer = Peer {
            rtc,
            channel: None,
            pending: None,
            open: false,
            closed: false,
        };
        for candidate in self.local.clone() {
            peer.rtc.add_local_candidate(candidate);
            self.drain(0, &mut peer);
        }
        peer
    }

    /// Starts connection `conn` from this side: the offer, with the data
    /// channel, goes out as a signal.
    pub(crate) fn connect(&mut self, conn: u64) {
        let mut peer = self.new_peer();
        let mut api = peer.rtc.sdp_api();
        api.add_channel_with_config(ChannelConfig {
            label: CHANNEL_LABEL.into(),
            ordered: false,
            reliability: Reliability::MaxRetransmits { retransmits: 0 },
            negotiated: None,
            protocol: String::new(),
        });
        match api.apply() {
            Some((offer, pending)) => {
                peer.pending = Some(pending);
                self.signals.push_back((
                    conn,
                    Signal::Offer {
                        sdp: offer.to_sdp_string(),
                    },
                ));
            }
            None => peer.closed = true,
        }
        self.drain(conn, &mut peer);
        self.peers.insert(conn, peer);
    }

    /// A signal from the other end of `conn`; an offer starts it.
    pub(crate) fn signal(&mut self, conn: u64, signal: Signal) {
        if let Signal::Offer { sdp } = &signal {
            let mut peer = self.new_peer();
            let answer = SdpOffer::from_sdp_string(sdp)
                .ok()
                .and_then(|offer| peer.rtc.sdp_api().accept_offer(offer).ok());
            match answer {
                Some(answer) => self.signals.push_back((
                    conn,
                    Signal::Answer {
                        sdp: answer.to_sdp_string(),
                    },
                )),
                None => peer.closed = true,
            }
            self.drain(conn, &mut peer);
            self.peers.insert(conn, peer);
            return;
        }
        let Some(mut peer) = self.peers.remove(&conn) else {
            return;
        };
        match signal {
            Signal::Answer { sdp } => {
                let accepted = match (peer.pending.take(), SdpAnswer::from_sdp_string(&sdp)) {
                    (Some(pending), Ok(answer)) => peer.rtc.sdp_api().accept_answer(pending, answer).is_ok(),
                    _ => false,
                };
                if !accepted {
                    peer.closed = true;
                }
            }
            Signal::Candidate { candidate } => {
                // A browser's `.local` (mDNS) host candidates can't be
                // resolved here and fail to parse: the browser's checks
                // still reach us, and ICE learns its address from them.
                let line = candidate.strip_prefix("a=").unwrap_or(&candidate);
                if let Ok(c) = Candidate::from_sdp_string(line) {
                    peer.rtc.add_remote_candidate(c);
                }
            }
            Signal::Offer { .. } | Signal::Bye => {}
        }
        self.drain(conn, &mut peer);
        self.peers.insert(conn, peer);
    }

    /// Reads the socket, runs every connection's timers up to `now`, and
    /// asks the STUN servers.
    pub(crate) fn advance(&mut self, now: Duration) {
        self.now = self.now.max(now);
        self.ask_stun();
        for i in 0..self.turn.len() {
            self.turn[i].poll(self.now, &mut self.turn_out);
            self.flush_turn(i);
        }
        let mut buf = [0u8; 4096];
        for _ in 0..READS {
            let Ok(Some((n, from))) = self.socket.recv_from(&mut buf) else {
                break;
            };
            self.receive(from, &buf[..n]);
        }
        let at = self.instant();
        let ids: Vec<u64> = self.peers.keys().copied().collect();
        for conn in ids {
            let Some(mut peer) = self.peers.remove(&conn) else {
                continue;
            };
            // Every advance, not only at str0m's deadline: a new connection
            // reports no deadline until its first timeout, and its ICE checks
            // only start then.
            if !peer.closed {
                if peer.rtc.handle_input(Input::Timeout(at)).is_err() {
                    peer.closed = true;
                }
                self.drain(conn, &mut peer);
            }
            self.peers.insert(conn, peer);
        }
    }

    fn ask_stun(&mut self) {
        for i in 0..self.stun.len() {
            let q = &mut self.stun[i];
            if q.next > self.now {
                continue;
            }
            if q.sent >= STUN_TRIES {
                q.again(self.now + KEEPALIVE);
                continue;
            }
            q.next = self.now + Duration::from_millis(250 << q.sent);
            q.sent += 1;
            let (server, request) = (q.server, stun::binding_request(q.transaction));
            let _ = self.socket.send_to(&request, server);
        }
    }

    /// Sends what TURN client `i` wants sent, and acts on what it says.
    fn flush_turn(&mut self, i: usize) {
        let server = self.turn[i].server();
        for datagram in self.turn_out.drain(..) {
            let _ = self.socket.send_to(&datagram, server);
        }
        while let Some(event) = self.turn[i].next_event() {
            match event {
                TurnEvent::Allocated { relayed, mapped } => {
                    if let Some(mapped) = mapped.filter(|_| !self.relay_only) {
                        self.reflexive(mapped);
                    }
                    if let Ok(candidate) = Candidate::relayed(relayed, self.base, "udp") {
                        self.add_local(candidate);
                    }
                }
                TurnEvent::Data { peer, bytes } => {
                    if let Some(relayed) = self.turn[i].relayed() {
                        self.deliver(peer, relayed, &bytes);
                    }
                }
                TurnEvent::Lost { relayed, why } => {
                    self.local.retain(|c| c.addr() != relayed);
                    self.errors.push_back(format!("TURN server {server}: {why}"));
                }
                // Without its relayed address, ICE uses the other pairs;
                // the game hears why from `poll`.
                TurnEvent::Failed(why) => self.errors.push_back(format!("TURN server {server}: {why}")),
            }
        }
    }

    fn receive(&mut self, from: SocketAddr, packet: &[u8]) {
        if let Some(i) = self.turn.iter().position(|t| t.server() == from)
            && self.turn[i].receive(packet, self.now)
        {
            self.flush_turn(i);
            return;
        }
        if stun::is_stun(packet)
            && let Some(q) = self.stun.iter_mut().find(|q| q.server == from)
            && let Some(mapped) = stun::mapped_address(packet, q.transaction)
        {
            q.again(self.now + KEEPALIVE);
            if let Some(old) = q
                .mapped
                .replace(mapped)
                .filter(|&old| old != mapped && old != self.base)
            {
                self.local.retain(|c| c.addr() != old);
            }
            self.reflexive(mapped);
            return;
        }
        if self.relay_only {
            return; // Nothing but the relayed path, even if a peer finds us.
        }
        self.deliver(from, self.base, packet);
    }

    /// A packet from `from` to our candidate at `to` (the socket's
    /// address, or a relayed one), for the connection it belongs to.
    fn deliver(&mut self, from: SocketAddr, to: SocketAddr, packet: &[u8]) {
        let Ok(receive) = Receive::new(Protocol::Udp, from, to, packet) else {
            return;
        };
        let input = Input::Receive(self.instant(), receive);
        let Some((&conn, _)) = self.peers.iter().find(|(_, p)| !p.closed && p.rtc.accepts(&input)) else {
            return;
        };
        let Some(mut peer) = self.peers.remove(&conn) else {
            return;
        };
        if peer.rtc.handle_input(input).is_err() {
            peer.closed = true;
        }
        self.drain(conn, &mut peer);
        self.peers.insert(conn, peer);
    }

    /// The NAT maps the socket to `mapped`: offer it on every connection.
    fn reflexive(&mut self, mapped: SocketAddr) {
        if mapped == self.base {
            return;
        }
        if let Ok(candidate) = Candidate::server_reflexive(mapped, self.base, "udp") {
            self.add_local(candidate);
        }
    }

    /// Offers one more local candidate on every connection (and on every
    /// later one).
    fn add_local(&mut self, candidate: Candidate) {
        if self.local.iter().any(|c| c.addr() == candidate.addr()) {
            return;
        }
        self.local.push(candidate.clone());
        let ids: Vec<u64> = self.peers.keys().copied().collect();
        for conn in ids {
            let Some(mut peer) = self.peers.remove(&conn) else {
                continue;
            };
            if let Some(added) = peer.rtc.add_local_candidate(candidate.clone()) {
                self.signals.push_back((
                    conn,
                    Signal::Candidate {
                        candidate: added.to_sdp_string(),
                    },
                ));
            }
            self.drain(conn, &mut peer);
            self.peers.insert(conn, peer);
        }
    }

    /// Takes everything str0m has to say after a change: packets to send,
    /// events, the next timeout.
    fn drain(&mut self, conn: u64, peer: &mut Peer) {
        loop {
            match peer.rtc.poll_output() {
                Ok(Output::Timeout(_)) => break,
                Ok(Output::Transmit(t)) => {
                    // From a relayed candidate: through its TURN server, and
                    // nowhere once that address is lost.
                    match self.turn.iter().position(|c| c.relayed() == Some(t.source)) {
                        Some(i) => {
                            self.turn[i].send(t.destination, &t.contents, self.now, &mut self.turn_out);
                            self.flush_turn(i);
                        }
                        None if t.source == self.base && !self.relay_only => {
                            let _ = self.socket.send_to(&t.contents, t.destination);
                        }
                        None => {}
                    }
                }
                Ok(Output::Event(event)) => match event {
                    Event::ChannelOpen(id, _) => {
                        peer.channel = Some(id);
                        peer.open = true;
                    }
                    Event::ChannelData(data) => {
                        if self.inbox.len() < INBOX && data.data.len() <= MAX_MESSAGE {
                            self.inbox.push_back((conn, data.data));
                        }
                    }
                    Event::ChannelClose(_) | Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        peer.closed = true;
                    }
                    _ => {}
                },
                Err(_) => {
                    peer.closed = true;
                    break;
                }
            }
        }
        if !peer.rtc.is_alive() {
            peer.closed = true;
        }
    }

    pub(crate) fn send(&mut self, conn: u64, bytes: &[u8]) -> bool {
        let Some(mut peer) = self.peers.remove(&conn) else {
            return false;
        };
        let sent = match (peer.open && !peer.closed, peer.channel) {
            (true, Some(id)) => peer
                .rtc
                .channel(id)
                .is_some_and(|mut channel| channel.write(true, bytes).unwrap_or(false)),
            _ => false,
        };
        if sent {
            self.drain(conn, &mut peer);
        }
        self.peers.insert(conn, peer);
        sent
    }

    /// A failure of the agent's own: a TURN allocation that failed
    /// (refused credentials, a server that never answered), once each.
    pub(crate) fn take_error(&mut self) -> Option<String> {
        self.errors.pop_front()
    }

    pub(crate) fn recv(&mut self, buf: &mut [u8]) -> Option<(u64, usize)> {
        while let Some((conn, bytes)) = self.inbox.pop_front() {
            if bytes.len() <= buf.len() {
                buf[..bytes.len()].copy_from_slice(&bytes);
                return Some((conn, bytes.len()));
            }
        }
        None
    }

    pub(crate) fn take_signal(&mut self) -> Option<(u64, Signal)> {
        self.signals.pop_front()
    }

    pub(crate) fn is_open(&self, conn: u64) -> bool {
        self.peers.get(&conn).is_some_and(|p| p.open && !p.closed)
    }

    pub(crate) fn is_closed(&self, conn: u64) -> bool {
        self.peers.get(&conn).is_none_or(|p| p.closed)
    }

    pub(crate) fn close(&mut self, conn: u64) {
        if let Some(mut peer) = self.peers.remove(&conn) {
            if peer.rtc.close().is_ok() {
                self.drain(conn, &mut peer);
            }
            self.inbox.retain(|(c, _)| *c != conn);
            self.signals.retain(|(c, _)| *c != conn);
        }
    }
}

/// A fresh random STUN transaction id.
fn transaction() -> [u8; 12] {
    let a = super::messages::random_u64().to_le_bytes();
    let b = super::messages::random_u64().to_le_bytes();
    let mut id = [0u8; 12];
    id[..8].copy_from_slice(&a);
    id[8..].copy_from_slice(&b[..4]);
    id
}

/// The address of the interface that routes to the internet: connecting a
/// UDP socket only picks a route, nothing is sent. Loopback if there is
/// no route.
fn primary_ip(v4: bool) -> IpAddr {
    let (bind, probe): (SocketAddr, SocketAddr) = if v4 {
        (
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            // TEST-NET-1 (RFC 5737): routed like the internet, never used.
            SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 9)),
        )
    } else {
        (
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
            // The documentation prefix (RFC 3849).
            SocketAddr::from((Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1), 9)),
        )
    };
    UdpSocket::bind(bind)
        .and_then(|s| s.connect(probe).and_then(|()| s.local_addr()))
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_unspecified())
        .unwrap_or(if v4 {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        })
}

/// The addresses of a `stun:host[:port]` URL in the socket's family; other
/// schemes (TURN) give none.
fn resolve_stun(url: &str, v4: bool) -> io::Result<Vec<SocketAddr>> {
    if url.starts_with("turn:") || url.starts_with("turns:") {
        return Ok(Vec::new());
    }
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{url}: {why}"));
    let rest = url.strip_prefix("stun:").ok_or_else(|| invalid("not a stun: URL"))?;
    resolve(url, rest, v4)
}

/// The addresses of a `turn:host[:port]` URL in the socket's family; TLS
/// (`turns:`) and TCP (`?transport=tcp`) servers are for browsers and give
/// none.
fn resolve_turn(url: &str, v4: bool) -> io::Result<Vec<SocketAddr>> {
    if url.starts_with("turns:") {
        return Ok(Vec::new());
    }
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{url}: {why}"));
    let rest = url.strip_prefix("turn:").ok_or_else(|| invalid("not a turn: URL"))?;
    if let Some((_, query)) = rest.split_once('?')
        && query.split('&').any(|kv| kv.eq_ignore_ascii_case("transport=tcp"))
    {
        return Ok(Vec::new());
    }
    resolve(url, rest, v4)
}

/// `host[:port][?query]` of an ICE server URL (port 3478 when left out),
/// looked up in the socket's family.
fn resolve(url: &str, rest: &str, v4: bool) -> io::Result<Vec<SocketAddr>> {
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{url}: {why}"));
    let rest = rest.split('?').next().unwrap_or_default();
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (ip, after) = v6.split_once(']').ok_or_else(|| invalid("unclosed IPv6 address"))?;
        (ip, after.strip_prefix(':'))
    } else {
        match rest.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        }
    };
    if host.is_empty() {
        return Err(invalid("no host"));
    }
    let port = match port {
        Some(p) => p.parse().map_err(|_| invalid("bad port"))?,
        None => stun::DEFAULT_PORT,
    };
    // A name that doesn't resolve (offline) leaves this server out.
    Ok((host, port)
        .to_socket_addrs()
        .map(|addrs| addrs.filter(|a| a.is_ipv4() == v4).collect())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stun_urls_resolve_ip_literals_and_skip_turn() {
        assert_eq!(
            resolve_stun("stun:192.0.2.10", true).unwrap(),
            ["192.0.2.10:3478".parse().unwrap()]
        );
        assert_eq!(
            resolve_stun("stun:[2001:db8::1]:5000", false).unwrap(),
            ["[2001:db8::1]:5000".parse().unwrap()]
        );
        assert!(
            resolve_stun("stun:192.0.2.10", false).unwrap().is_empty(),
            "other family"
        );
        assert!(resolve_stun("turn:192.0.2.10:3478", true).unwrap().is_empty());
        assert_eq!(
            resolve_turn("turn:192.0.2.10?transport=udp", true).unwrap(),
            ["192.0.2.10:3478".parse().unwrap()]
        );
        assert!(resolve_turn("turn:192.0.2.10?transport=tcp", true).unwrap().is_empty());
        assert!(resolve_turn("turns:192.0.2.10:5349", true).unwrap().is_empty());
        assert!(resolve_turn("stun:192.0.2.10", true).is_err());
        for bad in ["http://x", "stun:", "stun:host:port"] {
            assert_eq!(
                resolve_stun(bad, true).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{bad}"
            );
        }
    }
}
