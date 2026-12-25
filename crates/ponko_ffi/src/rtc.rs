//! WebRTC message endpoints from C (Rust `NetMessages::host_rtc`,
//! `join_rtc`), signaled through a lobby client: browser and desktop
//! players in a lobby room connect peer to peer. The endpoint is then an
//! ordinary `PonkoNetMessages`. Needs the `webrtc` feature; without it the
//! calls fail with an error naming it.

use std::ffi::c_char;

use crate::lobby::PonkoLobby;
use crate::messages::PonkoNetMessages;
use crate::{PonkoStatus, boundary, invalid};

/// A TURN server, which relays between players who can't reach each other
/// (Rust `RtcConfig::turn`).
/// ```
/// let t = ponko_ffi::PonkoTurnServer { url: c"turn:192.0.2.10:3478".as_ptr(), username: c"u".as_ptr(), credential: c"p".as_ptr() };
/// assert!(!t.url.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoTurnServer {
    /// `turn:host:port`; `turns:` servers are used in browsers only.
    pub url: *const c_char,
    /// The account on it.
    pub username: *const c_char,
    /// Its password.
    pub credential: *const c_char,
}

/// How WebRTC peers find each other (Rust `RtcConfig`): start from
/// `ponko_rtc_config_default()`, which reaches players on the same network
/// and hosts with a public address.
/// ```
/// assert!(ponko_ffi::ponko_rtc_config_default().stun_urls.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoRtcConfig {
    /// STUN servers: space-separated `stun:host:port` URLs; null for none.
    pub stun_urls: *const c_char,
    /// TURN servers; null for none.
    pub turn_servers: *const PonkoTurnServer,
    /// How many `turn_servers` there are.
    pub turn_server_count: usize,
    /// Connect through the TURN servers only, so the other side never learns
    /// this machine's address.
    pub relay_only: bool,
    /// The UDP socket's address ("0.0.0.0:7800"); null for any port of every
    /// interface. Ignored in a browser.
    pub bind: *const c_char,
    /// An IP address to offer as this machine's own, for a server behind port
    /// forwarding; null finds one. Ignored in a browser.
    pub host_address: *const c_char,
}

/// No STUN or TURN servers, and any UDP port.
/// ```
/// assert!(!ponko_ffi::ponko_rtc_config_default().relay_only);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_rtc_config_default() -> PonkoRtcConfig {
    PonkoRtcConfig {
        stun_urls: std::ptr::null(),
        turn_servers: std::ptr::null(),
        turn_server_count: 0,
        relay_only: false,
        bind: std::ptr::null(),
        host_address: std::ptr::null(),
    }
}

/// # Safety
/// `config` null or readable, with its strings and servers.
#[cfg(feature = "webrtc")]
unsafe fn settings(config: *const PonkoRtcConfig) -> Result<ponko::net::rtc::RtcConfig, crate::Failure> {
    use crate::ctx::text;
    // SAFETY: null or readable, as the caller promises.
    let given = unsafe { config.as_ref() }
        .copied()
        .unwrap_or(ponko_rtc_config_default());
    let mut config = ponko::net::rtc::RtcConfig::new();
    if !given.stun_urls.is_null() {
        // SAFETY: a non-null string under the caller contract.
        for url in unsafe { text(given.stun_urls) }?.split_whitespace() {
            config = config.stun(url);
        }
    }
    // SAFETY: readable for its count under the caller contract.
    for turn in unsafe { crate::replication::slice(given.turn_servers, given.turn_server_count, "turn_servers") }? {
        // SAFETY: NUL-terminated strings under the caller contract.
        let (url, username, credential) = unsafe { (text(turn.url)?, text(turn.username)?, text(turn.credential)?) };
        config = config.turn(url, username, credential);
    }
    if given.relay_only {
        if given.turn_server_count == 0 {
            return Err(invalid("relay_only needs a TURN server: nothing connects without one"));
        }
        config = config.relay_only();
    }
    if !given.bind.is_null() {
        // SAFETY: a non-null string under the caller contract.
        let bind = unsafe { text(given.bind) }?;
        config = config.bind(
            bind.parse()
                .map_err(|_| invalid("bind is not an address such as 0.0.0.0:7800"))?,
        );
    }
    if !given.host_address.is_null() {
        // SAFETY: a non-null string under the caller contract.
        let ip = unsafe { text(given.host_address) }?;
        config = config.host_address(
            ip.parse()
                .map_err(|_| invalid("host_address is not an IP address such as 192.0.2.10"))?,
        );
    }
    Ok(config)
}

#[cfg(feature = "webrtc")]
fn failed(e: ponko::prelude::Error) -> crate::Failure {
    crate::invalid_owned(ponko::prelude::Error::new(e.kind(), format!("webrtc: {}", e.message())))
}

/// Hosts a message endpoint that takes up to `max_clients` (1..=1024)
/// clients over WebRTC, signaled through `lobby`'s room (the host is
/// normally the room's host). `config`: null for `ponko_rtc_config_default`.
/// Poll `lobby` every frame too. Requires the `webrtc` feature.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// Unstable: the guide's "Peer to peer over WebRTC" is experimental, so this may change
/// or go in any release (STABILITY.md, "Unstable").
/// cbindgen:prefix=/* Unstable: experimental (book/src/webrtc.md) */
///
/// # Safety
/// `lobby` live or null; `config` null or readable, with its servers, its
/// strings null or NUL-terminated (a server's not null); `out_endpoint`
/// writable. On failure it is set to null.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_net_messages_rtc_host(std::ptr::null_mut(), std::ptr::null(), 4, std::ptr::null_mut()) } as u32, 0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_rtc_host(
    lobby: *mut PonkoLobby,
    config: *const PonkoRtcConfig,
    max_clients: usize,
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
        let lobby = crate::lobby::live(lobby)?;
        #[cfg(feature = "webrtc")]
        {
            // SAFETY: forwarded caller contract.
            let config = unsafe { settings(config)? };
            let net =
                ponko::net::NetMessages::host_rtc(lobby.client.signaling(), config, max_clients).map_err(failed)?;
            // SAFETY: forwarded caller contract.
            unsafe { crate::ctx::out(out_endpoint, crate::messages::wrap(net)) }
        }
        #[cfg(not(feature = "webrtc"))]
        {
            let _ = (lobby, config, max_clients);
            Err(invalid("ponko_ffi was built without the `webrtc` feature"))
        }
    })
}

/// Joins the host that lobby member `host` (the room's host, from
/// `ponko_lobby_state`) runs, over WebRTC signaled through `lobby`. Poll
/// the endpoint until it reports the host connected, and `lobby` every
/// frame too. `config` as `ponko_net_messages_rtc_host`. Requires the
/// `webrtc` feature.
///
/// Ownership: on success `out_endpoint` receives an owned endpoint, the
/// caller's; free it with ponko_net_messages_free. (or give it to
/// ponko_game_messages, which takes it over).
///
/// Unstable: the guide's "Peer to peer over WebRTC" is experimental, so this may change
/// or go in any release (STABILITY.md, "Unstable").
/// cbindgen:prefix=/* Unstable: experimental (book/src/webrtc.md) */
///
/// # Safety
/// As `ponko_net_messages_rtc_host`.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_net_messages_rtc_join(std::ptr::null_mut(), 1, std::ptr::null(), std::ptr::null_mut()) } as u32, 0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_rtc_join(
    lobby: *mut PonkoLobby,
    host: u32,
    config: *const PonkoRtcConfig,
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
        let lobby = crate::lobby::live(lobby)?;
        if host == 0 {
            return Err(invalid("host member id is zero"));
        }
        #[cfg(feature = "webrtc")]
        {
            // SAFETY: forwarded caller contract.
            let config = unsafe { settings(config)? };
            let net =
                ponko::net::NetMessages::join_rtc(lobby.client.signaling(), u64::from(host), config).map_err(failed)?;
            // SAFETY: forwarded caller contract.
            unsafe { crate::ctx::out(out_endpoint, crate::messages::wrap(net)) }
        }
        #[cfg(not(feature = "webrtc"))]
        {
            let _ = (lobby, config);
            Err(invalid("ponko_ffi was built without the `webrtc` feature"))
        }
    })
}

/// The lobby member id behind connected `peer` of a WebRTC endpoint, or
/// zero for an unknown peer or another kind of endpoint.
///
/// Unstable: the guide's "Peer to peer over WebRTC" is experimental, so this may change
/// or go in any release (STABILITY.md, "Unstable").
/// cbindgen:prefix=/* Unstable: experimental (book/src/webrtc.md) */
///
/// # Safety
/// Live/null endpoint; writable output.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_net_messages_rtc_peer(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_net_messages_rtc_peer(
    endpoint: *mut PonkoNetMessages,
    peer: u64,
    out_member: *mut u32,
) -> PonkoStatus {
    boundary(|| {
        let m = crate::messages::live(endpoint)?;
        #[cfg(feature = "webrtc")]
        let member = m
            .net
            .rtc_signal_peer(ponko::net::PeerId::from_bits(peer))
            .and_then(|p| u32::try_from(p).ok())
            .unwrap_or(0);
        #[cfg(not(feature = "webrtc"))]
        let member = {
            let _ = (m, peer);
            0u32
        };
        // SAFETY: forwarded caller contract.
        unsafe { crate::ctx::out(out_member, member) }
    })
}
