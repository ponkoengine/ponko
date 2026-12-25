//! Lockstep over Steam (feature `steam`): Steam's relays carry the packets
//! (no port forwarding, no IP addresses), and players find each other
//! through a friends-only Steam lobby: invites from the overlay, or the
//! lobby id.

use std::collections::VecDeque;
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6};
use std::sync::{Arc, Mutex};

use super::lockstep::{Role, Session, Transport};
use super::steam_messages::{Crew, SteamApi, SteamLobby, SteamLobbyVisibility, accept_sessions, real};
use super::{Lockstep, SteamClient, SteamLobbyId, SteamUserId};

/// Steam ids travel inside the session as addresses in a private IPv6 range,
/// so the lockstep code is the same for UDP and Steam.
const PREFIX: [u16; 4] = [0xfd63, 0x7261, 0x6262, 0x7900];
/// "The lobby owner", before we know who that is.
pub(super) const HOST: SocketAddr = SocketAddr::V6(SocketAddrV6::new(
    Ipv6Addr::new(0xfd63, 0x7261, 0x6262, 0x7900, 0, 0, 0, 0),
    1,
    0,
    0,
));

pub(super) fn addr(id: SteamUserId) -> SocketAddr {
    let b = id.raw();
    let ip = Ipv6Addr::new(
        PREFIX[0],
        PREFIX[1],
        PREFIX[2],
        PREFIX[3],
        (b >> 48) as u16,
        (b >> 32) as u16,
        (b >> 16) as u16,
        b as u16,
    );
    SocketAddr::V6(SocketAddrV6::new(ip, 0, 0, 0))
}
pub(super) fn steam_id(a: SocketAddr) -> Option<SteamUserId> {
    let SocketAddr::V6(v6) = a else { return None };
    let s = v6.ip().segments();
    if s[..4] != PREFIX || a == HOST {
        return None;
    }
    Some(SteamUserId::from_raw(
        u64::from(s[4]) << 48 | u64::from(s[5]) << 32 | u64::from(s[6]) << 16 | u64::from(s[7]),
    ))
}

/// Lockstep's channel of Steam Networking Messages.
const CHANNEL: u32 = 0;
/// A lockstep datagram at most, as over UDP.
const PACKET_LIMIT: usize = 1500;

struct Steam {
    lobby: SteamLobby,
    crew: Crew,
    me: SocketAddr,
    inbox: VecDeque<(SteamUserId, Vec<u8>)>,
    /// Whether Steam was asked for news since the last time `recv` ran dry.
    polled: bool,
    error: Option<String>,
    told: bool,
}

impl Steam {
    /// Makes a lobby for `players`, or joins one.
    fn new(api: Arc<dyn SteamApi>, join: Option<SteamLobbyId>, players: u32) -> Steam {
        Steam {
            me: addr(api.me()),
            lobby: SteamLobby::start(api, join, SteamLobbyVisibility::FriendsOnly, players),
            crew: Crew::new(join.is_none()),
            inbox: VecDeque::new(),
            polled: false,
            error: None,
            told: false,
        }
    }

    /// Runs Steam's callbacks, and takes what arrived.
    fn poll(&mut self) {
        if let Err(e) = self.lobby.poll()
            && !self.told
        {
            self.told = true;
            self.error = Some(if self.crew.hosting() {
                format!("could not create a Steam lobby: {}", e.message())
            } else {
                "could not join the Steam lobby (full, closed or not a friend's)".into()
            });
        }
        self.crew.look(&self.lobby);
        self.inbox.extend(self.lobby.api().receive());
    }
}

impl Transport for Steam {
    fn send(&mut self, to: SocketAddr, data: &[u8]) {
        // Not joined yet, or gone: the hello is resent.
        let Some(peer) = self.crew.member(to) else { return };
        // Lost packets are resent anyway.
        let _ = self.lobby.api().send(peer, data);
    }

    fn recv(&mut self, buf: &mut [u8]) -> Option<(SocketAddr, usize)> {
        if !self.polled {
            self.polled = true;
            self.poll();
        }
        while let Some((peer, data)) = self.inbox.pop_front() {
            // The lobby decides who is in the session.
            let Some(from) = self.crew.sender(peer) else { continue };
            if data.len() > buf.len().min(PACKET_LIMIT) {
                continue;
            }
            buf[..data.len()].copy_from_slice(&data);
            return Some((from, data.len()));
        }
        self.polled = false;
        None
    }

    fn local_addr(&self) -> SocketAddr {
        self.me
    }

    fn error(&mut self) -> Option<String> {
        self.error.take()
    }

    fn departed(&mut self) -> Option<(SocketAddr, &'static str)> {
        self.crew.next_departed()
    }

    fn steam_lobby(&self) -> Option<&SteamLobby> {
        Some(&self.lobby)
    }
}

impl Lockstep {
    /// Hosts a session for `players` (2–8) on Steam: creates a friends-only
    /// lobby that friends join from the Steam overlay ("Join game", or an
    /// invite from [`steam_invite`](Self::steam_invite)). Packets go through
    /// Steam's relays: no port forwarding, no addresses to type.
    ///
    /// `client` is your game's [`SteamClient`]. Feature `steam`.
    ///
    /// ```no_run
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let client = ponko::net::SteamClient::init_app(480).expect("is Steam running?"); // 480: Valve's test app
    /// let net = ponko::net::Lockstep::steam_host(&client, 2); // give it to `Game::lockstep`
    /// # let _ = net;
    /// ```
    ///
    /// # Panics
    ///
    /// Unless `players` is 2 to 8.
    #[must_use]
    pub fn steam_host(client: &SteamClient, players: usize) -> Lockstep {
        assert!(
            (2..=super::MAX_PLAYERS).contains(&players),
            "Steam: expected 2 to 8 players; pass a player count in that range"
        );
        accept_sessions(client);
        let steam = Steam::new(real(client, CHANNEL), None, players as u32);
        Lockstep::with(Session::new(Box::new(steam), Role::Host), 0, players)
    }

    /// Joins the Steam lobby `lobby` (its host's session): from an invite
    /// the game was launched with ([`steam_lobby_from_args`]), or a lobby id
    /// shown by the host. Feature `steam`.
    ///
    /// ```no_run
    /// # use ponko_net::ponko;
    /// use ponko::prelude::*;
    /// let client = ponko::net::SteamClient::init_app(480).expect("is Steam running?");
    /// let net = match ponko::net::steam_lobby_from_args() {
    ///     Some(lobby) => ponko::net::Lockstep::steam_join(&client, lobby), // accepted an invite
    ///     None => ponko::net::Lockstep::steam_host(&client, 2),
    /// };
    /// # let _ = net; // give it to `Game::lockstep`
    /// ```
    #[must_use]
    pub fn steam_join(client: &SteamClient, lobby: SteamLobbyId) -> Lockstep {
        accept_sessions(client);
        let steam = Steam::new(real(client, CHANNEL), Some(lobby), 0);
        Lockstep::with(Session::new(Box::new(steam), Role::Client(HOST)), 0, 0)
    }

    /// The Steam lobby of this session, once created or joined (`None`
    /// for other sessions).
    #[must_use]
    pub fn steam_lobby(&self) -> Option<SteamLobbyId> {
        self.session.as_ref()?.transport.steam_lobby()?.id()
    }

    /// Opens the Steam overlay's dialog to invite friends to this
    /// session's lobby. Does nothing until the lobby exists, or without Steam.
    pub fn steam_invite(&self) {
        if let Some(lobby) = self.session.as_ref().and_then(|s| s.transport.steam_lobby()) {
            // An error only says that the lobby doesn't exist yet.
            let _ = lobby.invite();
        }
    }
}

/// The lobby of a Steam invite this game was launched with (Steam starts
/// the game with `+connect_lobby <id>` when a friend accepts an invite
/// while it isn't running). Feature `steam`.
///
/// ```
/// # use ponko_net::ponko;
/// // Not launched from an invite here.
/// assert!(ponko::net::steam_lobby_from_args().is_none());
/// ```
pub fn steam_lobby_from_args() -> Option<SteamLobbyId> {
    lobby_in_args(std::env::args())
}

fn lobby_in_args(args: impl IntoIterator<Item = String>) -> Option<SteamLobbyId> {
    let mut args = args.into_iter().skip_while(|a| a != "+connect_lobby").skip(1);
    args.next()?.parse().ok()
}

/// Waits up to `timeout` for the player to accept a friend's Steam invite
/// to a lobby, while the game is running (Steam tells a running game
/// instead of starting it). For a "join a friend" screen before the
/// game starts; [`steam_lobby_from_args`] covers invites accepted while it
/// wasn't running. Feature `steam`.
///
/// ```no_run
/// # use ponko_net::ponko;
/// use ponko::prelude::*;
/// let client = ponko::net::SteamClient::init_app(480).expect("is Steam running?");
/// println!("accept your friend's invite in Steam...");
/// if let Some(lobby) = ponko::net::steam_wait_for_invite(&client, std::time::Duration::from_secs(120)) {
///     let net = ponko::net::Lockstep::steam_join(&client, lobby); // give it to `Game::lockstep`
///     # let _ = net;
/// }
/// ```
#[must_use]
pub fn steam_wait_for_invite(client: &SteamClient, timeout: std::time::Duration) -> Option<SteamLobbyId> {
    let accepted = Arc::new(Mutex::new(None));
    let seen = accepted.clone();
    let _listening = client
        .inner
        .register_callback(move |r: steamworks::GameLobbyJoinRequested| {
            *seen.lock().expect("invite") = Some(r.lobby_steam_id);
        });
    let start = ponko_base::clock::Instant::now();
    while start.elapsed() < timeout {
        client.run_callbacks();
        if let Some(lobby) = *accepted.lock().expect("invite") {
            return Some(SteamLobbyId::from_unstable(lobby));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockstepState;

    #[test]
    fn steam_ids_round_trip_through_addresses() {
        let id = SteamUserId::from_raw(76_561_197_960_287_930);
        assert_eq!(steam_id(addr(id)), Some(id));
        assert_eq!(steam_id(HOST), None, "the host placeholder is no one");
        assert_eq!(steam_id("127.0.0.1:7777".parse().unwrap()), None);
    }

    #[test]
    fn invite_lobby_is_read_from_launch_arguments() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            lobby_in_args(args(&["game", "+connect_lobby", "109775241090369130"])),
            Some(SteamLobbyId::from_raw(109_775_241_090_369_130))
        );
        assert_eq!(lobby_in_args(args(&["game", "+connect_lobby"])), None);
        assert_eq!(lobby_in_args(args(&["game", "+connect_lobby", "not-a-lobby"])), None);
        assert_eq!(lobby_in_args(args(&["game", "--headless"])), None);
    }

    use crate::steam_messages::testing::{State, api};

    type World = Arc<Mutex<State>>;

    /// What a transport reads in one poll.
    fn read(t: &mut Steam) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut buf = [0; 1500];
        std::iter::from_fn(|| t.recv(&mut buf).map(|(from, n)| (from, buf[..n].to_vec()))).collect()
    }
    /// Player 1 hosts; the others join its lobby. Everyone polled once.
    fn session(players: u64) -> (Vec<Steam>, World) {
        let world = World::default();
        let mut all = vec![Steam::new(api(&world, 1), None, players as u32)];
        for me in 2..=players {
            all.push(Steam::new(api(&world, me), Some(SteamLobbyId::from_raw(1)), 0));
        }
        for t in &mut all {
            assert_eq!(read(t), []);
            assert_eq!(t.error(), None);
        }
        (all, world)
    }
    fn player(id: u64) -> SocketAddr {
        addr(SteamUserId::from_raw(id))
    }

    #[test]
    fn packets_travel_between_the_host_and_the_lobbys_players() {
        let (mut all, _world) = session(3);
        all[1].send(HOST, b"hello");
        assert_eq!(read(&mut all[0]), [(player(2), b"hello".to_vec())]);
        all[0].send(player(2), b"welcome");
        assert_eq!(read(&mut all[1]), [(HOST, b"welcome".to_vec())]);
        assert_eq!(read(&mut all[2]), []);
        assert_eq!(
            all[0].steam_lobby().and_then(SteamLobby::id),
            Some(SteamLobbyId::from_raw(1))
        );
    }

    #[test]
    fn only_the_lobbys_players_reach_a_session() {
        let (mut all, world) = session(3);
        // Someone who is not in the lobby, and a player who isn't the host.
        api(&world, 99).send(SteamUserId::from_raw(1), b"hello").unwrap();
        api(&world, 3).send(SteamUserId::from_raw(2), b"not the host").unwrap();
        assert_eq!(read(&mut all[0]), []);
        assert_eq!(read(&mut all[1]), []);
        all[0].send(player(99), b"welcome");
        assert_eq!(api(&world, 99).receive(), []);
    }

    #[test]
    fn a_player_who_leaves_the_lobby_is_told_at_once() {
        let (mut all, _world) = session(3);
        all.pop();
        read(&mut all[0]);
        read(&mut all[1]);
        assert_eq!(all[0].departed(), Some((player(3), "left the Steam lobby")));
        assert_eq!(all[0].departed(), None);
        assert_eq!(all[1].departed(), None, "not the host");
    }

    #[test]
    fn a_new_owner_of_the_lobby_is_not_the_sessions_host() {
        let (mut all, world) = session(3);
        all.remove(0);
        assert_eq!(world.lock().unwrap().rooms[&1].owner, 2, "Steam picks another player");
        for t in &mut all {
            t.send(HOST, b"input");
            read(t);
            assert_eq!(t.departed(), Some((HOST, "the host left the Steam lobby")));
        }
        assert_eq!(read(&mut all[0]), [], "nobody takes player 2 for the host");
    }

    #[test]
    fn an_empty_member_list_is_not_everybody_leaving() {
        let (mut all, world) = session(2);
        let members = std::mem::take(&mut world.lock().unwrap().rooms.get_mut(&1).unwrap().members);
        read(&mut all[0]);
        assert_eq!(all[0].departed(), None);
        world.lock().unwrap().rooms.get_mut(&1).unwrap().members = members;
        all[1].send(HOST, b"still here");
        assert_eq!(read(&mut all[0]), [(player(2), b"still here".to_vec())]);
    }

    #[test]
    fn a_lobby_that_cant_be_joined_is_one_error() {
        let world = World::default();
        let mut t = Steam::new(api(&world, 2), Some(SteamLobbyId::from_raw(1)), 0);
        read(&mut t);
        let e = t.error().unwrap();
        assert!(e.contains("could not join the Steam lobby"), "{e}");
        read(&mut t);
        assert_eq!(t.error(), None);
    }

    #[test]
    fn a_whole_session_starts_and_ends_when_its_host_leaves_the_lobby() {
        let (mut all, world) = session(2);
        let client = Session::new(Box::new(all.pop().unwrap()), Role::Client(HOST));
        let mut client = Lockstep::with(client, 0, 0);
        let host = Session::new(Box::new(all.pop().unwrap()), Role::Host);
        let mut host = Lockstep::with(host, 0, 2);
        let start = ponko_base::clock::Instant::now();
        for ms in 0..5000 {
            let now = start + std::time::Duration::from_millis(ms);
            host.ready_at(0, now);
            client.ready_at(0, now);
            if client.state() == LockstepState::Running && host.state() == LockstepState::Running {
                break;
            }
        }
        assert_eq!(
            (host.state(), client.state()),
            (LockstepState::Running, LockstepState::Running)
        );
        // The host's game crashed: Steam takes it out of the lobby.
        world.lock().unwrap().rooms.get_mut(&1).unwrap().members.remove(0);
        client.ready_at(0, start + std::time::Duration::from_secs(5));
        assert_eq!(client.state(), LockstepState::Lost);
        assert_eq!(client.error(), Some("the host left the Steam lobby"));
    }
}
