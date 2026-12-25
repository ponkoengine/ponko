//! Message networking from C (Rust `NetMessages`): the game owns an
//! endpoint, polls it every frame, sends bytes on a reliable or an
//! unreliable lane, and reads connection and message events one at a time.

use std::ffi::{CString, c_char};
use std::time::Duration;

use ponko::net::Lane;
use ponko::net::LinkQuality;
use ponko::net::MessageEvent;
use ponko::net::NetMessages;
use ponko::net::PeerId;

use crate::ctx::{out, text};
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::{Failure, PonkoStatus, boundary, invalid};

fn failed(e: ponko::prelude::Error) -> Failure {
    crate::invalid_owned(ponko::prelude::Error::new(
        e.kind(),
        format!("messages: {}", e.message()),
    ))
}

/// A message endpoint from `ponko_net_messages_host`, `_join` or
/// `_loopback`. Free it with `ponko_net_messages_free`.
pub struct PonkoNetMessages {
    pub(crate) net: NetMessages,
    /// The event last handed out: its bytes and reason stay valid until
    /// the next `ponko_net_messages_next_event`.
    current: Option<MessageEvent>,
    reason: CString,
}

/// Which lane a message travels on (Rust `Lane`).
/// ```
/// let _ = ponko_ffi::PonkoLane::PONKO_LANE_RELIABLE;
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoLane {
    /// Arrives, once, in the order sent (chat, purchases, state changes).
    PONKO_LANE_RELIABLE = 0,
    /// May be lost; late ones are dropped (positions, aim).
    PONKO_LANE_UNRELIABLE = 1,
    /// Reliable delivery without ordering.
    PONKO_LANE_RELIABLE_UNORDERED = 2,
}

/// What a `PonkoMessageEvent` is.
/// ```
/// let _ = ponko_ffi::PonkoMessageEventKind::PONKO_MESSAGE;
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoMessageEventKind {
    /// `peer` connected.
    PONKO_MESSAGE_CONNECTED = 0,
    /// `peer` left or timed out; `reason` says why.
    PONKO_MESSAGE_DISCONNECTED = 1,
    /// `peer` sent `len` bytes at `bytes` on `lane`.
    PONKO_MESSAGE = 2,
}

/// One event from `ponko_net_messages_next_event`. `bytes` and `reason`
/// stay valid until the next call on the same endpoint (or its free).
/// ```
/// let e = ponko_ffi::PonkoMessageEvent::default();
/// assert_eq!(e.len, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoMessageEvent {
    /// What happened.
    pub kind: PonkoMessageEventKind,
    /// Who it's about. The host is always peer 0.
    pub peer: u64,
    /// The message's lane.
    pub lane: PonkoLane,
    /// The message (null for other events).
    pub bytes: *const u8,
    /// Its length in bytes.
    pub len: usize,
    /// Why a peer disconnected (NUL-terminated; empty for other events).
    pub reason: *const c_char,
}
impl Default for PonkoMessageEvent {
    fn default() -> Self {
        Self {
            kind: PonkoMessageEventKind::PONKO_MESSAGE_CONNECTED,
            peer: 0,
            lane: PonkoLane::PONKO_LANE_RELIABLE,
            bytes: std::ptr::null(),
            len: 0,
            reason: c"".as_ptr(),
        }
    }
}

/// Traffic counters (Rust `MessageStats`).
/// ```
/// assert_eq!(ponko_ffi::PonkoMessageStats::default().bytes_sent, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoMessageStats {
    /// Packets sent.
    pub packets_sent: u64,
    /// Bytes sent, headers included.
    pub bytes_sent: u64,
    /// Packets received.
    pub packets_received: u64,
    /// Bytes received, headers included.
    pub bytes_received: u64,
}

pub(crate) fn wrap(net: NetMessages) -> *mut PonkoNetMessages {
    Box::into_raw(Box::new(PonkoNetMessages {
        net,
        current: None,
        reason: CString::default(),
    }))
}
pub(crate) fn live<'a>(m: *mut PonkoNetMessages) -> Result<&'a mut PonkoNetMessages, Failure> {
    // SAFETY: callers pass null or a live endpoint.
    unsafe { m.as_mut() }.ok_or_else(|| invalid("endpoint is null"))
}
fn lane(l: PonkoLane) -> Lane {
    match l {
        PonkoLane::PONKO_LANE_RELIABLE => Lane::Reliable,
        PonkoLane::PONKO_LANE_UNRELIABLE => Lane::Unreliable,
        PonkoLane::PONKO_LANE_RELIABLE_UNORDERED => Lane::ReliableUnordered,
    }
}
/// # Safety
/// `bytes` must hold `len` bytes when `len` > 0.
unsafe fn payload<'a>(bytes: *const u8, len: usize) -> Result<&'a [u8], Failure> {
    if len == 0 {
        Ok(&[])
    } else if bytes.is_null() {
        Err(invalid("bytes is null"))
    } else {
        // SAFETY: forwarded caller contract.
        Ok(unsafe { std::slice::from_raw_parts(bytes, len) })
    }
}

/// Hosts at `addr` (e.g. "0.0.0.0:7777"; port 0 picks a free one) for up to
/// `max_clients` clients. Plain UDP: not authenticated or encrypted.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_host(c"127.0.0.1:0".as_ptr(), 4, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `addr` NUL-terminated; `out_endpoint` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_host(
    addr: *const c_char,
    max_clients: usize,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let addr = text(addr)?;
        if out_endpoint.is_null() {
            return Err(invalid("output is null"));
        }
        out(
            out_endpoint,
            wrap(NetMessages::host(addr, max_clients).map_err(failed)?),
        )
    })
}

/// Lets players in a browser join this host too (Rust
/// `NetMessages::accept_web`): over WebSocket on `addr` (TCP, "0.0.0.0:7778";
/// port 0 picks one, written to `*out_port` if not null) with
/// `ponko_net_messages_join_web`, next to UDP clients and within the same
/// `max_clients`. Only for an endpoint of `ponko_net_messages_host`, once.
/// Plain ws://: put a TLS proxy in front for pages on https. If the port
/// can't be opened, the endpoint is as it was.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_accept_web(std::ptr::null_mut(), c"127.0.0.1:0".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `addr` NUL-terminated; `out_port` null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_accept_web(
    endpoint: *mut PonkoNetMessages,
    addr: *const c_char,
    out_port: *mut u16,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        // SAFETY: forwarded caller contract.
        let addr = unsafe { text(addr)? };
        m.net.open_web(addr).map_err(failed)?;
        if !out_port.is_null() {
            // SAFETY: checked non-null; caller supplies writable storage.
            unsafe { out_port.write(m.net.web_addr().map_or(0, |a| a.port())) };
        }
        Ok(())
    })
}

/// Joins a host over WebSocket at `url`, its `ponko_net_messages_accept_web`
/// address ("ws://192.168.1.20:7778"): how a game in a browser joins (Rust
/// `NetMessages::join_web`). A page on https needs wss://. Otherwise as
/// `ponko_net_messages_join`.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_join_web(c"ws://127.0.0.1:7778".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `url` NUL-terminated; `out_endpoint` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_join_web(
    url: *const c_char,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let url = text(url)?;
        if out_endpoint.is_null() {
            return Err(invalid("output is null"));
        }
        out(out_endpoint, wrap(NetMessages::join_web(url).map_err(failed)?))
    })
}

/// Joins a host at `addr` (e.g. "192.168.1.5:7777"). `PONKO_MESSAGE_CONNECTED`
/// for peer 0 (the host) arrives once it answers.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_join(c"127.0.0.1:7777".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `addr` NUL-terminated; `out_endpoint` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_join(
    addr: *const c_char,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let addr = text(addr)?;
        if out_endpoint.is_null() {
            return Err(invalid("output is null"));
        }
        out(out_endpoint, wrap(NetMessages::join(addr).map_err(failed)?))
    })
}

/// `players` endpoints joined in memory (the first hosts), for tests: they
/// talk without sockets. Writes `players` pointers to `out_endpoints`; free
/// each one.
///
/// Ownership: on success `out_endpoints` receives two owned endpoints, the
/// caller's; free each with ponko_net_messages_free (or give it to
/// ponko_game_messages, which takes it over).
///
/// ```
/// let mut e = [std::ptr::null_mut(); 2];
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_loopback(2, e.as_mut_ptr()) } as u32, 0);
/// for p in e { unsafe { ponko_ffi::ponko_net_messages_free(p) } }
/// ```
/// # Safety
/// `out_endpoints` writable for `players` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_loopback(
    players: usize,
    out_endpoints: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    boundary(|| {
        if out_endpoints.is_null() {
            return Err(invalid("output is null"));
        }
        if players < 2 {
            return Err(invalid("a loopback needs at least 2 players"));
        }
        for (i, net) in NetMessages::loopback(players).into_iter().enumerate() {
            // SAFETY: the caller made room for `players` pointers.
            unsafe { out_endpoints.add(i).write(wrap(net)) };
        }
        Ok(())
    })
}

/// The version of `PonkoLoopbackLink` this header describes.
pub const PONKO_LOOPBACK_LINK_VERSION: u32 = 1;

/// What an in-memory link does to datagrams (Rust `LinkQuality`), for
/// `ponko_net_messages_loopback_link`: loses a share of them and delays
/// each by a fixed time plus a random part, so some overtake others. The
/// dice are a hash of the seed, the sender and the datagram's number: the
/// same seed loses and delays the same datagrams on every run. A versioned
/// descriptor: set the header, fill it with `ponko_loopback_link_defaults`
/// (a perfect link), change what you need.
///
/// Version 1: every field below.
/// ```
/// use ponko_ffi::*;
/// let mut link: PonkoLoopbackLink = unsafe { std::mem::zeroed() };
/// (link.struct_size, link.version) = (size_of::<PonkoLoopbackLink>() as u32, PONKO_LOOPBACK_LINK_VERSION);
/// assert_eq!(unsafe { ponko_loopback_link_defaults(&mut link) }, PonkoStatus::PONKO_OK);
/// assert_eq!((link.loss, link.delay, link.jitter, link.seed), (0.0, 0.0, 0.0, 0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoLoopbackLink {
    /// `sizeof(PonkoLoopbackLink)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_LOOPBACK_LINK_VERSION` as the caller compiled it.
    pub version: u32,
    /// The share of datagrams lost, 0 to 1. Default 0.
    pub loss: f64,
    /// Seconds every datagram takes at the least. Default 0.
    pub delay: f64,
    /// Seconds a datagram may take on top, picked per datagram: one delayed
    /// more than the gap to the next arrives after it. Default 0.
    pub jitter: f64,
    /// Another seed loses and delays other datagrams. Default 0.
    pub seed: u64,
}

const _: () = assert!(
    std::mem::offset_of!(PonkoLoopbackLink, struct_size) == 0 && std::mem::offset_of!(PonkoLoopbackLink, version) == 4
);
impl Versioned for PonkoLoopbackLink {
    const NAME: &'static str = "PonkoLoopbackLink";
    const VERSION: u32 = PONKO_LOOPBACK_LINK_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(Self, seed) + size_of::<u64>()),
            _ => None,
        }
    }
}

impl Default for PonkoLoopbackLink {
    fn default() -> Self {
        Self {
            struct_size: size_of::<Self>() as u32,
            version: PONKO_LOOPBACK_LINK_VERSION,
            loss: 0.0,
            delay: 0.0,
            jitter: 0.0,
            seed: 0,
        }
    }
}

/// Seconds as a duration: finite and not negative, or an error naming `what`.
fn seconds(value: f64, what: &'static str) -> Result<Duration, Failure> {
    Duration::try_from_secs_f64(value).map_err(|_| invalid(what))
}

pub(crate) fn link_from_c(c: &PonkoLoopbackLink) -> Result<LinkQuality, Failure> {
    if !(0.0..=1.0).contains(&c.loss) {
        return Err(invalid("PonkoLoopbackLink: loss must be a share from 0 to 1"));
    }
    let ms = |value, what| Ok::<_, Failure>(seconds(value, what)?.as_secs_f32() * 1000.0);
    Ok(LinkQuality::new()
        .loss(c.loss)
        .delay_ms(ms(
            c.delay,
            "PonkoLoopbackLink: delay must be finite seconds, 0 or more",
        )?)
        .jitter_ms(ms(
            c.jitter,
            "PonkoLoopbackLink: jitter must be finite seconds, 0 or more",
        )?)
        .seed(c.seed))
}

/// Fills the fields of `link`'s version with the defaults: a perfect link,
/// nothing lost or delayed. `struct_size` and `version` must be set first.
///
/// Ownership: `link` is the caller's, written during the call only.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_loopback_link_defaults(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `link` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_loopback_link_defaults(link: *mut PonkoLoopbackLink) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(link, &PonkoLoopbackLink::default()) })
}

/// `ponko_net_messages_loopback` over a link that loses, delays and
/// reorders datagrams as `link` says, the same ones on every run (Rust
/// `NetMessages::loopback_link`): native tests of a game's netcode on a bad
/// network. The delays count on the endpoints' protocol clocks: poll them
/// together every frame with `ponko_net_messages_poll_elapsed` (or a
/// game's clock, `ponko_net_messages_game_clock`) for runs that repeat
/// exactly. `PONKO_INVALID_ARGUMENT` for a loss outside 0 to 1, a negative
/// or non-finite delay or jitter, or fewer than 2 or more than 1025
/// players.
///
/// Ownership: `link` is read during the call only; on success
/// `out_endpoints` receives `players` owned endpoints, the caller's; free
/// each with ponko_net_messages_free (or give it to ponko_game_messages).
/// ```
/// use ponko_ffi::*;
/// let link = PonkoLoopbackLink { loss: 0.1, jitter: 0.05, seed: 3, ..Default::default() };
/// let mut e = [std::ptr::null_mut(); 2];
/// assert_eq!(unsafe { ponko_net_messages_loopback_link(2, &link, e.as_mut_ptr()) }, PonkoStatus::PONKO_OK);
/// for p in e { unsafe { ponko_net_messages_free(p) } }
/// let bad = PonkoLoopbackLink { loss: 1.5, ..Default::default() };
/// assert_eq!(unsafe { ponko_net_messages_loopback_link(2, &bad, e.as_mut_ptr()) }, PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
/// # Safety
/// `link` null or a readable descriptor with its header set;
/// `out_endpoints` writable for `players` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_loopback_link(
    players: usize,
    link: *const PonkoLoopbackLink,
    out_endpoints: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let link = link_from_c(&read_desc(link, PonkoLoopbackLink::default())?)?;
        if out_endpoints.is_null() {
            return Err(invalid("output is null"));
        }
        if !(2..=1025).contains(&players) {
            return Err(invalid("a loopback needs 2 to 1025 players"));
        }
        for (i, net) in NetMessages::loopback_link(players, link).into_iter().enumerate() {
            // SAFETY: the caller made room for `players` pointers.
            out_endpoints.add(i).write(wrap(net));
        }
        Ok(())
    })
}

/// Closes an endpoint (without telling peers; disconnect them first for
/// that). Null does nothing.
/// ```
/// unsafe { ponko_ffi::ponko_net_messages_free(std::ptr::null_mut()) };
/// ```
/// # Safety
/// `endpoint` null or live; not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_free(endpoint: *mut PonkoNetMessages) {
    if !endpoint.is_null() {
        // SAFETY: forwarded caller contract.
        drop(unsafe { Box::from_raw(endpoint) });
    }
}

/// How long a silent peer may stay connected, in milliseconds.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_set_timeout(std::ptr::null_mut(), 5000) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_set_timeout(endpoint: *mut PonkoNetMessages, ms: u64) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        // `timeout` takes the endpoint by value; swap a placeholder in meanwhile.
        let net = std::mem::replace(&mut m.net, placeholder());
        m.net = net.timeout(Duration::from_millis(ms));
        Ok(())
    })
}
fn placeholder() -> NetMessages {
    NetMessages::loopback(2).swap_remove(0)
}

/// The UDP port this endpoint listens on (0 for loopback ones).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_local_port(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `out_port` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_local_port(
    endpoint: *mut PonkoNetMessages,
    out_port: *mut u16,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        let port = m.net.local_addr().map_or(0, |a| a.port());
        // SAFETY: forwarded caller contract.
        unsafe { out(out_port, port) }
    })
}

/// Sends `len` bytes (at most 1 MiB) to `peer` on `lane`. Clients send to
/// the host, peer 0.
/// ```
/// use ponko_ffi::PonkoLane::PONKO_LANE_RELIABLE;
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_send(std::ptr::null_mut(), 0, PONKO_LANE_RELIABLE, std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `bytes` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_send(
    endpoint: *mut PonkoNetMessages,
    peer: u64,
    lane_: PonkoLane,
    bytes: *const u8,
    len: usize,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        // SAFETY: forwarded caller contract.
        let bytes = unsafe { payload(bytes, len)? };
        m.net.send(PeerId::from_bits(peer), lane(lane_), bytes).map_err(failed)
    })
}

/// Sends `len` bytes to every connected peer on `lane`.
/// ```
/// use ponko_ffi::PonkoLane::PONKO_LANE_UNRELIABLE;
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_send_to_all(std::ptr::null_mut(), PONKO_LANE_UNRELIABLE, std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `bytes` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_send_to_all(
    endpoint: *mut PonkoNetMessages,
    lane_: PonkoLane,
    bytes: *const u8,
    len: usize,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        // SAFETY: forwarded caller contract.
        let bytes = unsafe { payload(bytes, len)? };
        m.net.send_to_all(lane(lane_), bytes).map_err(failed)
    })
}

/// Sends what's queued and receives what arrived. Call it once a frame,
/// then read events until there are none.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_poll(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_poll(endpoint: *mut PonkoNetMessages) -> PonkoStatus {
    boundary(|| live(endpoint)?.net.poll().map_err(failed))
}

/// `ponko_net_messages_poll` on a clock of the caller's: protocol time
/// moves on by `seconds` (Rust `NetMessages::poll_elapsed`), not by the
/// wall clock. For tests that step loopback endpoints frame by frame (a
/// lossy `ponko_net_messages_loopback_link` delays by this clock), and for
/// replays. The first poll starts the clock; don't mix it with
/// `ponko_net_messages_poll` on one endpoint. `PONKO_INVALID_ARGUMENT` for a
/// negative or non-finite `seconds`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_poll_elapsed(std::ptr::null_mut(), 0.016) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_poll_elapsed(endpoint: *mut PonkoNetMessages, seconds: f64) -> PonkoStatus {
    boundary(|| {
        let elapsed = self::seconds(seconds, "elapsed must be finite seconds, 0 or more")?;
        live(endpoint)?.net.poll_elapsed(elapsed).map_err(failed)
    })
}

/// Takes the oldest event into `*out_event`; `*out_found` is false when
/// there are none left. Its bytes and reason stay valid until the next call.
/// ```
/// let mut e = Default::default();
/// let mut found = true;
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_next_event(std::ptr::null_mut(), &mut e, &mut found) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_next_event(
    endpoint: *mut PonkoNetMessages,
    out_event: *mut PonkoMessageEvent,
    out_found: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        if out_event.is_null() || out_found.is_null() {
            return Err(invalid("output is null"));
        }
        // An event newer than `PonkoMessageEventKind` is skipped: C has no
        // value for it yet.
        m.current = loop {
            match m.net.next_event() {
                Some(
                    event
                    @ (MessageEvent::Connected(_) | MessageEvent::Disconnected(..) | MessageEvent::Message { .. }),
                ) => break Some(event),
                None => break None,
                Some(_) => {}
            }
        };
        let mut e = PonkoMessageEvent::default();
        match &m.current {
            None => {
                // SAFETY: checked non-null above.
                return unsafe { out(out_found, false) };
            }
            Some(MessageEvent::Connected(peer)) => e.peer = peer.to_bits(),
            Some(MessageEvent::Disconnected(peer, reason)) => {
                e.kind = PonkoMessageEventKind::PONKO_MESSAGE_DISCONNECTED;
                e.peer = peer.to_bits();
                m.reason = CString::new(reason.replace('\0', " ")).unwrap_or_default();
                e.reason = m.reason.as_ptr();
            }
            Some(MessageEvent::Message { peer, lane, bytes }) => {
                e.kind = PonkoMessageEventKind::PONKO_MESSAGE;
                e.peer = peer.to_bits();
                e.lane = match lane {
                    Lane::Reliable => PonkoLane::PONKO_LANE_RELIABLE,
                    Lane::Unreliable => PonkoLane::PONKO_LANE_UNRELIABLE,
                    Lane::ReliableUnordered => PonkoLane::PONKO_LANE_RELIABLE_UNORDERED,
                };
                e.bytes = bytes.as_ptr();
                e.len = bytes.len();
            }
            // Skipped above.
            Some(_) => return Err(invalid("an event C has no kind for")),
        }
        // SAFETY: checked non-null above.
        unsafe {
            out_event.write(e);
            out(out_found, true)
        }
    })
}

/// Disconnects `peer`, telling it so.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_disconnect(std::ptr::null_mut(), 1) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_disconnect(endpoint: *mut PonkoNetMessages, peer: u64) -> PonkoStatus {
    boundary(|| live(endpoint)?.net.disconnect(PeerId::from_bits(peer)).map_err(failed))
}

/// Disconnects `peer` with a line for the player, which is the reason in the
/// other side's event (Rust `NetMessages::disconnect_because`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_disconnect_because(std::ptr::null_mut(), 1, c"Bye".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `why` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_disconnect_because(
    endpoint: *mut PonkoNetMessages,
    peer: u64,
    why: *const c_char,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let why = unsafe { crate::ctx::text(why)? };
        let net = &mut live(endpoint)?.net;
        net.disconnect_because(PeerId::from_bits(peer), why).map_err(failed)
    })
}

/// How good the connection to a peer is (Rust `PeerQuality`).
/// ```
/// assert_eq!(ponko_ffi::PonkoPeerQuality::default().loss, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoPeerQuality {
    /// Seconds to the peer and back.
    pub round_trip: f32,
    /// How much that changes from packet to packet, in seconds.
    pub jitter: f32,
    /// The share of the peer's packets that got lost, 0 to 1.
    pub loss: f32,
}

/// How good the connection to `peer` is (Rust `NetMessages::quality`).
/// `out_found` is false for the first moments and for an unknown peer.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_quality(null_mut(), 1, null_mut(), null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; writable outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_quality(
    endpoint: *mut PonkoNetMessages,
    peer: u64,
    out_quality: *mut PonkoPeerQuality,
    out_found: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        let found = live(endpoint)?.net.quality(PeerId::from_bits(peer));
        let quality = found.map_or(PonkoPeerQuality::default(), |q| PonkoPeerQuality {
            round_trip: q.round_trip.as_secs_f32(),
            jitter: q.jitter.as_secs_f32(),
            loss: q.loss,
        });
        // SAFETY: forwarded caller contract.
        unsafe {
            out(out_quality, quality)?;
            out(out_found, found.is_some())
        }
    })
}

/// Traffic so far.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_stats(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `out_stats` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_stats(
    endpoint: *mut PonkoNetMessages,
    out_stats: *mut PonkoMessageStats,
) -> PonkoStatus {
    boundary(|| {
        let s = live(endpoint)?.net.stats();
        // SAFETY: forwarded caller contract.
        unsafe {
            out(
                out_stats,
                PonkoMessageStats {
                    packets_sent: s.packets_sent,
                    bytes_sent: s.bytes_sent,
                    packets_received: s.packets_received,
                    bytes_received: s.bytes_received,
                },
            )
        }
    })
}

/// How many datagrams this endpoint couldn't send so far (Rust
/// `MessageStats::send_errors`): each counts as one the network lost, so a
/// number that keeps growing says the socket or transport is in trouble.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_send_errors(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `endpoint` null or live; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_send_errors(
    endpoint: *mut PonkoNetMessages,
    out_count: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        let count = live(endpoint)?.net.stats().send_errors;
        // SAFETY: forwarded caller contract.
        unsafe { out(out_count, count) }
    })
}

/// Host a message endpoint over Steam (the Networking Messages carrier);
/// requires the `steam` feature.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// # Safety
/// `out_endpoint` writable. On failure it is set to null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_steam_host(480, 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_steam_host(
    app_id: u32,
    max_clients: usize,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { steam_host(app_id, max_clients, None, out_endpoint) }
}

/// Host a message endpoint over Steam Networking Sockets: lobby members
/// open a connection to the host, relayed through Valve's network. For
/// dedicated hosts and games that want connections; joiners use
/// ponko_net_messages_steam_join as for any Steam host. `visibility` is
/// that of ponko_steam_lobby_create (0 friends-only, 1 public, 2 private).
/// Requires the `steam` feature.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// # Safety
/// `out_endpoint` writable. On failure it is set to null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_steam_sockets_host(480, 1, 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_steam_sockets_host(
    app_id: u32,
    visibility: u32,
    max_clients: usize,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { steam_host(app_id, max_clients, Some(visibility), out_endpoint) }
}

/// Messages without a visibility, Sockets with one.
///
/// # Safety
/// `out_endpoint` null or writable.
unsafe fn steam_host(
    app_id: u32,
    max_clients: usize,
    sockets: Option<u32>,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    boundary(|| {
        if out_endpoint.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: checked writable output under caller contract.
        unsafe {
            out_endpoint.write(std::ptr::null_mut());
        }
        if !(1..=249).contains(&max_clients) {
            return Err(invalid("max_clients must be 1..=249"));
        }
        if sockets.is_some_and(|v| v > 2) {
            return Err(invalid(
                "visibility must be 0 (friends-only), 1 (public) or 2 (private)",
            ));
        }
        #[cfg(feature = "steam")]
        {
            let client = crate::steam::client::get(app_id)?;
            let net = match sockets {
                Some(visibility) => {
                    let visibility = match visibility {
                        0 => ponko::net::SteamLobbyVisibility::FriendsOnly,
                        1 => ponko::net::SteamLobbyVisibility::Public,
                        _ => ponko::net::SteamLobbyVisibility::Private,
                    };
                    NetMessages::steam_sockets_host(&client, visibility, max_clients)
                }
                None => NetMessages::steam_host(&client, max_clients),
            };
            // SAFETY: forwarded caller contract.
            unsafe { out(out_endpoint, wrap(net.map_err(failed)?)) }
        }
        #[cfg(not(feature = "steam"))]
        {
            let _ = (app_id, max_clients, sockets);
            Err(invalid("ponko_ffi was built without the `steam` feature"))
        }
    })
}

/// Join a message endpoint over Steam; requires the `steam` feature.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// # Safety
/// `out_endpoint` writable. On failure it is set to null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_steam_join(480, 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_steam_join(
    app_id: u32,
    lobby: u64,
    out_endpoint: *mut *mut PonkoNetMessages,
) -> PonkoStatus {
    boundary(|| {
        if out_endpoint.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: checked writable output under caller contract.
        unsafe {
            out_endpoint.write(std::ptr::null_mut());
        }
        if lobby == 0 {
            return Err(invalid("lobby id is zero"));
        }
        #[cfg(feature = "steam")]
        {
            let client = crate::steam::client::get(app_id)?;
            let net = NetMessages::steam_join(&client, ponko::net::SteamLobbyId::from_raw(lobby)).map_err(failed)?;
            // SAFETY: forwarded caller contract.
            unsafe { out(out_endpoint, wrap(net)) }
        }
        #[cfg(not(feature = "steam"))]
        {
            let _ = (app_id, lobby);
            Err(invalid("ponko_ffi was built without the `steam` feature"))
        }
    })
}

/// Steam identity of a connected peer, or zero for unknown/non-Steam peers.
/// # Safety
/// Live/null endpoint; writable output.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_net_messages_steam_peer(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_steam_peer(
    endpoint: *mut PonkoNetMessages,
    peer: u64,
    output: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        let m = live(endpoint)?;
        #[cfg(feature = "steam")]
        let value = m.net.steam_peer(PeerId::from_bits(peer)).map_or(0, |id| id.raw());
        #[cfg(not(feature = "steam"))]
        let value = {
            let _ = (m, peer);
            0
        };
        // SAFETY: forwarded caller contract.
        unsafe { out(output, value) }
    })
}
