//! Playing together from a menu, from C: host, join, leave, and who plays
//! (Rust `ctx.net.host`, `join`, `leave`, `players`).
use std::ffi::c_char;

use ponko::net::{
    HostChanged, HostOptions, NearbyGame, NetPlayer, NetStatus, PeerId, PlayerJoined, PlayerLeft, SpawnPlayer,
};
use ponko::prelude::Entity;

use crate::ctx::{PonkoCtx, collect, ctx_access, events_kept, out, text};
use crate::game::build;
use crate::{PonkoGame, PonkoStatus, boundary, invalid_owned, write_text};

/// Bytes in a player's name, its NUL included.
/// ```
/// assert_eq!(ponko_ffi::PONKO_PLAYER_NAME_BYTES, 128);
/// ```
pub const PONKO_PLAYER_NAME_BYTES: usize = 128;

/// Someone in the game (Rust `NetPlayer`).
/// ```
/// assert_eq!(ponko_ffi::PonkoNetPlayer::default().name[0], 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoNetPlayer {
    /// Who it is: the owner `ponko_ctx_replicate` takes, the same on every
    /// machine, and again when the player comes back.
    pub id: u64,
    /// The round trip to the host in milliseconds: 0 for the host.
    pub ping_ms: u32,
    /// Whether the game runs on their machine.
    pub is_host: bool,
    /// Whether it is the player at this machine.
    pub is_me: bool,
    /// Whether they are still loading the shared level.
    pub loading: bool,
    /// What they are called: UTF-8, ends with a NUL, different for everyone.
    pub name: [c_char; PONKO_PLAYER_NAME_BYTES],
}

impl Default for PonkoNetPlayer {
    fn default() -> Self {
        Self {
            id: 0,
            ping_ms: 0,
            is_host: false,
            is_me: false,
            loading: false,
            name: [0; PONKO_PLAYER_NAME_BYTES],
        }
    }
}

fn player(id: PeerId, name: &str) -> PonkoNetPlayer {
    let mut p = PonkoNetPlayer {
        id: id.to_bits(),
        is_host: id == PeerId::HOST,
        ..PonkoNetPlayer::default()
    };
    write_name(&mut p.name, name);
    p
}

/// As much of `text` as fits into zeroed bytes, with the NUL.
fn write_name(to: &mut [c_char], text: &str) {
    let end = text.floor_char_boundary(to.len() - 1);
    for (to, from) in to.iter_mut().zip(text.as_bytes()[..end].iter()) {
        *to = *from as c_char;
    }
}

fn row(p: &NetPlayer) -> PonkoNetPlayer {
    PonkoNetPlayer {
        ping_ms: p.ping_ms,
        is_host: p.is_host,
        is_me: p.is_me,
        loading: p.loading,
        ..player(p.id, &p.name)
    }
}

/// Where a game's connection is (Rust `NetStatus`), whichever model it uses.
/// ```
/// assert_eq!(ponko_ffi::PonkoNetStatus::PONKO_NET_STATUS_ONLINE as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoNetStatus {
    /// No session.
    PONKO_NET_STATUS_OFFLINE,
    /// Waiting for the host's answer, or (lockstep) for the players.
    PONKO_NET_STATUS_CONNECTING,
    /// In a game.
    PONKO_NET_STATUS_ONLINE,
    /// The game couldn't start or ended; the text says why, for the player.
    PONKO_NET_STATUS_FAILED,
}

/// Whether others on the local network find a hosted game in their
/// `ponko_ctx_net_games_nearby` (Rust `HostOptions::nearby`).
/// ```
/// assert_eq!(ponko_ffi::PonkoNearby::PONKO_NEARBY_AUTO as u32, 0);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoNearby {
    /// A game joined by an address is found, one with a code isn't.
    PONKO_NEARBY_AUTO,
    /// It is found. Anybody on the network can join a game with a code then,
    /// without knowing the code.
    PONKO_NEARBY_SHOWN,
    /// It isn't found.
    PONKO_NEARBY_HIDDEN,
}

/// How to host (Rust `HostOptions`): start from
/// `ponko_host_options_default()`.
/// ```
/// assert_eq!(ponko_ffi::ponko_host_options_default().port, 7777);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoHostOptions {
    /// The host's own name; null for none.
    pub name: *const c_char,
    /// The most players, the host included (2 to 1025).
    pub players: u32,
    /// The UDP port to listen on (0: any free one).
    pub port: u16,
    /// The TCP port browsers join on; 0: none can.
    pub web_port: u16,
    /// Others join with a short code, through the lobby server
    /// (`ponko_game_lobby`), instead of an address.
    pub code: bool,
    /// Whether others on the local network find the game.
    pub nearby: PonkoNearby,
}

/// 4 players, port 7777, joined by address.
/// ```
/// assert_eq!(ponko_ffi::ponko_host_options_default().players, 4);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_host_options_default() -> PonkoHostOptions {
    PonkoHostOptions {
        name: std::ptr::null(),
        players: 4,
        port: ponko::net::DEFAULT_PORT,
        web_port: 0,
        code: false,
        nearby: PonkoNearby::PONKO_NEARBY_AUTO,
    }
}

/// The lobby server that gives games a code to join with (Rust
/// `Game::lobby`): "host:port", or a `ws://` or `wss://` URL.
/// # Safety
/// Live game; `addr` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_game_lobby(std::ptr::null_mut(), c"127.0.0.1:7700".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_lobby(game: *mut PonkoGame, addr: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        build(game, |g| match text(addr) {
            Ok(addr) => (g.lobby(addr), Ok(())),
            Err(e) => (g, Err(e)),
        })
    }
}

/// Starts a game others can join, with this machine as its server and this
/// player in it (Rust `ctx.net.host`). When it can't (the port is taken),
/// `ponko_last_error` has a sentence for the player, and so does
/// `ponko_ctx_net_status`.
/// # Safety
/// Live ctx; `options` null (the default) or readable, its name null or
/// NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_host(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_host(ctx: *mut PonkoCtx, options: *const PonkoHostOptions) -> PonkoStatus {
    boundary(|| {
        // SAFETY: null or readable, as the caller promises.
        let given = unsafe { options.as_ref() }
            .copied()
            .unwrap_or(ponko_host_options_default());
        let mut options = HostOptions::new().players(given.players as usize).port(given.port);
        if !given.name.is_null() {
            // SAFETY: forwarded caller contract.
            options = options.name(unsafe { text(given.name)? });
        }
        if given.web_port != 0 {
            options = options.web_port(given.web_port);
        }
        if given.code {
            options = options.code();
        }
        match given.nearby {
            PonkoNearby::PONKO_NEARBY_AUTO => {}
            PonkoNearby::PONKO_NEARBY_SHOWN => options = options.nearby(true),
            PonkoNearby::PONKO_NEARBY_HIDDEN => options = options.nearby(false),
        }
        // SAFETY: forwarded caller contract.
        unsafe { ctx_access(ctx, |c| c.net.host(options).map_err(invalid_owned)) }
    })
}

/// Joins the game at `to`, a code or an address, as `name` (Rust
/// `ctx.net.join`). `ponko_ctx_net_status` says how it goes.
/// # Safety
/// Live ctx; `to` and `name` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_join(std::ptr::null_mut(), c"127.0.0.1".as_ptr(), c"Jo".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_join(ctx: *mut PonkoCtx, to: *const c_char, name: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (to, name) = (text(to)?, text(name)?);
        ctx_access(ctx, |c| c.net.join(to, name).map_err(invalid_owned))
    })
}

/// Leaves the game, back to the menu (Rust `ctx.net.leave`): everything
/// replicated goes, and no server rules run here until the next host, join
/// or `ponko_ctx_net_play_offline`.
/// # Safety
/// Live ctx.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_leave(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_leave(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.net.leave();
            Ok(())
        })
    })
}

/// Server: takes a player out of the game and shows them `why` (Rust
/// `ctx.net.kick`).
/// # Safety
/// Live ctx; `why` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_kick(std::ptr::null_mut(), 1, c"Bye".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_kick(ctx: *mut PonkoCtx, player: u64, why: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let why = text(why)?;
        ctx_access(ctx, |c| {
            c.net.kick(PeerId::from_bits(player), why).map_err(invalid_owned)
        })
    })
}

/// Plays alone, after `ponko_ctx_net_leave` (Rust `ctx.net.play_offline`).
/// # Safety
/// Live ctx.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_play_offline(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_play_offline(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.net.play_offline();
            Ok(())
        })
    })
}

/// Whether this machine decides what happens: it hosts, or the game is
/// played alone (Rust `ctx.net.is_server`).
/// # Safety
/// Live ctx; writable output.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_is_server(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_is_server(ctx: *mut PonkoCtx, out_server: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { out(out_server, ctx_access(ctx, |c| Ok(c.net.is_server()))?) })
}

/// Where the connection is and how many play (Rust `ctx.net.status`), and
/// why it failed as text: `out_len` is its length without the NUL, always;
/// the text is written if it fits `capacity`.
/// # Safety
/// Live ctx; writable outputs; `buffer` holds `capacity` bytes (null with 0).
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_status(null_mut(), null_mut(), null_mut(), null_mut(), 0, null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_status(
    ctx: *mut PonkoCtx,
    out_status: *mut PonkoNetStatus,
    out_players: *mut u32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let status = unsafe { ctx_access(ctx, |c| Ok(c.net.status()))? };
        let (kind, players, why) = match status {
            NetStatus::Connecting => (PonkoNetStatus::PONKO_NET_STATUS_CONNECTING, 0, String::new()),
            NetStatus::Online { players } => (PonkoNetStatus::PONKO_NET_STATUS_ONLINE, players, String::new()),
            NetStatus::Failed(why) => (PonkoNetStatus::PONKO_NET_STATUS_FAILED, 0, why),
            _ => (PonkoNetStatus::PONKO_NET_STATUS_OFFLINE, 0, String::new()),
        };
        // SAFETY: forwarded caller contract.
        unsafe {
            write_text(buffer, capacity, out_len, &why)?;
            out(out_players, players as u32)?;
            out(out_status, kind)
        }
    })
}

/// Everyone in the game, the host first (Rust `ctx.net.players`): up to
/// `capacity` rows, and in `out_count` how many there are.
/// # Safety
/// Live ctx; `out_players` holds `capacity` rows (null with 0); writable count.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_players(null_mut(), null_mut(), 0, null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_players(
    ctx: *mut PonkoCtx,
    out_players: *mut PonkoNetPlayer,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            collect(out_players, capacity, out_count, &mut 0, |sink| {
                c.net.players().iter().for_each(|p| sink.push(row(p)));
            })
        })
    })
}

/// Bytes in a nearby game's address, its NUL included.
/// ```
/// assert_eq!(ponko_ffi::PONKO_NEARBY_ADDRESS_BYTES, 64);
/// ```
pub const PONKO_NEARBY_ADDRESS_BYTES: usize = 64;

/// A game on the local network (Rust `NearbyGame`): a row of
/// `ponko_ctx_net_games_nearby`.
/// ```
/// assert!(!ponko_ffi::PonkoNearbyGame::default().can_join);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoNearbyGame {
    /// Who plays in it now.
    pub players: u32,
    /// The most players.
    pub max_players: u32,
    /// The way there and back in milliseconds.
    pub ping_ms: u32,
    /// Whether it is the same version of the game as this one: another one
    /// can't be joined.
    pub same_version: bool,
    /// Whether this player can join: the same version, and a place is free.
    pub can_join: bool,
    /// What to give `ponko_ctx_net_join`; ends with a NUL.
    pub address: [c_char; PONKO_NEARBY_ADDRESS_BYTES],
    /// What its host is called: UTF-8, ends with a NUL.
    pub name: [c_char; PONKO_PLAYER_NAME_BYTES],
}

impl Default for PonkoNearbyGame {
    fn default() -> Self {
        Self {
            players: 0,
            max_players: 0,
            ping_ms: 0,
            same_version: false,
            can_join: false,
            address: [0; PONKO_NEARBY_ADDRESS_BYTES],
            name: [0; PONKO_PLAYER_NAME_BYTES],
        }
    }
}

fn nearby(g: &NearbyGame) -> PonkoNearbyGame {
    let mut row = PonkoNearbyGame {
        players: g.players as u32,
        max_players: g.max_players as u32,
        ping_ms: g.ping_ms,
        same_version: g.same_version,
        can_join: g.can_join(),
        ..PonkoNearbyGame::default()
    };
    write_name(&mut row.address, &g.address);
    write_name(&mut row.name, &g.name);
    row
}

/// Starts or stops looking for games on the local network, for
/// `ponko_ctx_net_games_nearby` (Rust `ctx.net.look_for_games`). Turn it on
/// while the list is on the screen: it asks everybody on the network once a
/// second. An error in a browser, which can't, and on a machine without a
/// network.
/// # Safety
/// Live ctx.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_look_for_games(std::ptr::null_mut(), true) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_look_for_games(ctx: *mut PonkoCtx, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.net.look_for_games(on).map_err(invalid_owned)) })
}

/// The games on the local network that others host with `ponko_ctx_net_host`,
/// while this machine looks for them (Rust `ctx.net.games_nearby`): up to
/// `capacity` rows, and in `out_count` how many there are. The first ones are
/// there within a second. Only hosts of this game are in it, told apart by
/// its title.
/// # Safety
/// Live ctx; `out_games` holds `capacity` rows (null with 0); writable count.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_games_nearby(null_mut(), null_mut(), 0, null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_games_nearby(
    ctx: *mut PonkoCtx,
    out_games: *mut PonkoNearbyGame,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            collect(out_games, capacity, out_count, &mut 0, |sink| {
                c.net.games_nearby().iter().for_each(|g| sink.push(nearby(g)));
            })
        })
    })
}

/// Another player hosts the game now (Rust `HostChanged`), after
/// `ponko_ctx_replication_when_the_host_leaves`. The host is always player 0,
/// so two players changed places: the new host got that id, and the last one
/// has the new host's if they come back. `ponko_host_changed_id_now` moves
/// what a game keeps by id along.
/// ```
/// assert_eq!(ponko_ffi::PonkoHostChanged::default().was, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoHostChanged {
    /// The id the new host had until now.
    pub was: u64,
    /// What they are called: UTF-8, ends with a NUL.
    pub name: [c_char; PONKO_PLAYER_NAME_BYTES],
}

impl Default for PonkoHostChanged {
    fn default() -> Self {
        Self {
            was: 0,
            name: [0; PONKO_PLAYER_NAME_BYTES],
        }
    }
}

/// The id now of the player who had `id` until the host changed (Rust
/// `HostChanged::id_now`); `id` itself if `changed` is null.
/// # Safety
/// `changed` null or readable.
/// ```
/// let changed = ponko_ffi::PonkoHostChanged { was: 3, ..Default::default() };
/// assert_eq!(unsafe { ponko_ffi::ponko_host_changed_id_now(&changed, 3) }, 0);
/// assert_eq!(unsafe { ponko_ffi::ponko_host_changed_id_now(&changed, 0) }, 3);
/// assert_eq!(unsafe { ponko_ffi::ponko_host_changed_id_now(&changed, 2) }, 2);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_host_changed_id_now(changed: *const PonkoHostChanged, id: u64) -> u64 {
    // SAFETY: null or readable, as the caller promises.
    match unsafe { changed.as_ref() } {
        Some(c) if id == c.was => PeerId::HOST.to_bits(),
        Some(c) if id == PeerId::HOST.to_bits() => c.was,
        _ => id,
    }
}

/// When the host left and another player hosts since this system last ran
/// (Rust `HostChanged`), as `ponko_ctx_net_joined`: on every machine, and on
/// the new host `ponko_ctx_net_is_server` is true from this frame on.
/// Ownership: `out_changes` receives a borrowed array, valid until the callback returns.
/// # Safety
/// Live ctx; writable outputs.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_host_changed(null_mut(), null_mut(), null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_host_changed(
    ctx: *mut PonkoCtx,
    out_changes: *mut *const PonkoHostChanged,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (ptr, len) = events_kept(ctx, |ev| {
            let changes = ev.read::<HostChanged>().iter().map(|h| {
                let mut row = PonkoHostChanged {
                    was: h.was.to_bits(),
                    ..PonkoHostChanged::default()
                };
                write_name(&mut row.name, &h.name);
                row
            });
            Ok(changes.collect())
        })?;
        out(out_changes, ptr)?;
        out(out_count, len)
    })
}

/// The code others join this game with (Rust `ctx.net.code`): empty until
/// the lobby server gave one.
/// # Safety
/// Live ctx; `buffer` holds `capacity` bytes (null with 0); writable length.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_code(null_mut(), null_mut(), 0, null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_code(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            write_text(buffer, capacity, out_len, c.net.code().unwrap_or_default())
        })
    })
}

/// The players who came into the game since this system last ran (Rust
/// `PlayerJoined`), this one and the host included. `id`, `name` and `is_host` are set. The array lives until
/// the callback returns.
/// Ownership: `out_players` receives a borrowed array, valid until the callback returns.
/// # Safety
/// Live ctx; writable outputs.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_joined(null_mut(), null_mut(), null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_joined(
    ctx: *mut PonkoCtx,
    out_players: *mut *const PonkoNetPlayer,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (ptr, len) = events_kept(ctx, |ev| {
            let joined = ev.read::<PlayerJoined>();
            Ok(joined.iter().map(|j| player(j.player, &j.name)).collect())
        })?;
        out(out_players, ptr)?;
        out(out_count, len)
    })
}

/// The players who left the game or lost the connection since this system
/// last ran (Rust `PlayerLeft`), as `ponko_ctx_net_joined`.
/// Ownership: `out_players` receives a borrowed array, valid until the callback returns.
/// # Safety
/// Live ctx; writable outputs.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_left(null_mut(), null_mut(), null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_left(
    ctx: *mut PonkoCtx,
    out_players: *mut *const PonkoNetPlayer,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (ptr, len) = events_kept(ctx, |ev| {
            let left = ev.read::<PlayerLeft>();
            Ok(left.iter().map(|l| player(l.player, &l.name)).collect())
        })?;
        out(out_players, ptr)?;
        out(out_count, len)
    })
}

/// Server: the players who need a character since this system last ran (Rust
/// `SpawnPlayer`): when they are in the game, the host and a player alone
/// too. Always empty on a client. As `ponko_ctx_net_joined`.
/// Ownership: `out_players` receives a borrowed array, valid until the callback returns.
/// # Safety
/// Live ctx; writable outputs.
/// ```
/// use std::ptr::null_mut;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_spawn_players(null_mut(), null_mut(), null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_spawn_players(
    ctx: *mut PonkoCtx,
    out_players: *mut *const PonkoNetPlayer,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (ptr, len) = events_kept(ctx, |ev| {
            let spawns = ev.read::<SpawnPlayer>();
            Ok(spawns.iter().map(|s| player(s.player, &s.name)).collect())
        })?;
        out(out_players, ptr)?;
        out(out_count, len)
    })
}

/// Server: takes every player to the level at `path`, those who join later
/// included (Rust `Ctx::load_shared_level`). In a game played alone it is
/// `ponko_ctx_load_scene`.
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_shared_level(std::ptr::null_mut(), c"levels/two.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_shared_level(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| c.load_shared_level(path).map_err(invalid_owned))
    })
}

/// While players load a shared level: the part of them that is ready, from 0
/// to 1; -1 once it is played (Rust `ctx.net.level_loading`).
/// `PonkoNetPlayer::loading` says who isn't there yet.
/// # Safety
/// Live ctx; writable output.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_level_loading(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_level_loading(ctx: *mut PonkoCtx, out_ready: *mut f32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        out(
            out_ready,
            ctx_access(ctx, |c| Ok(c.net.level_loading().unwrap_or(-1.0)))?,
        )
    })
}

/// Plays the running game over a bad connection, both ways, whatever it is
/// connected with (Rust `ctx.net.simulate_link`); null ends it. It is the
/// link of `ponko_net_messages_loopback_link`: start from
/// `ponko_loopback_link_defaults`. A phone is about 0.05 s of delay, 0.03 s
/// of jitter and 0.02 lost. In a debug build `PONKO_NET_LINK=mobile` in the
/// environment does it without code.
/// # Safety
/// Live ctx; `link` null or readable, its header set.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_simulate_link(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_simulate_link(
    ctx: *mut PonkoCtx,
    link: *const crate::PonkoLoopbackLink,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let link = if link.is_null() {
            None
        } else {
            let link = crate::descriptors::read_desc(link, crate::PonkoLoopbackLink::default())?;
            Some(crate::messages::link_from_c(&link)?)
        };
        ctx_access(ctx, |c| {
            c.net.simulate_link(link);
            Ok(())
        })
    })
}

/// Whether `entity` belongs to the player at this machine: the same question
/// on a client, on the host and alone (Rust `ctx.net.is_mine`).
/// # Safety
/// Live ctx; writable output.
/// ```
/// let mut mine = false;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_is_mine(std::ptr::null_mut(), 0, &mut mine) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_is_mine(ctx: *mut PonkoCtx, entity: u64, out_mine: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        out(
            out_mine,
            ctx_access(ctx, |c| Ok(c.net.is_mine(Entity::from_bits(entity))))?,
        )
    })
}

/// The first thing the player at this machine owns, usually their character
/// (Rust `ctx.net.my_player`); 0 before it is there.
/// # Safety
/// Live ctx; writable output.
/// ```
/// let mut entity = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_net_my_player(std::ptr::null_mut(), &mut entity) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_net_my_player(ctx: *mut PonkoCtx, out_entity: *mut u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        out(
            out_entity,
            ctx_access(ctx, |c| Ok(c.net.my_player().map_or(0, |e| e.to_bits())))?,
        )
    })
}
