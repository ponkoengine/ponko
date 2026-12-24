//! Playing together from a menu: `ctx.net.host`, `join`, `leave` and the
//! list of players, over [`NetMessages`] (and a lobby server for codes).

use std::collections::BTreeMap;

use ponko_ecs::World;

mod next_host;
pub(crate) use next_host::swapped;

use super::player_key::{self, Key, Me};
use super::{NetMessages, NetStatus, PeerId, Replication};
use crate::error::{Error, ErrorKind};
use crate::events::Events;
use crate::storage::Storage;
use ponko_net::internal::{self, one_line};

/// The UDP port games host on unless [`HostOptions::port`] says otherwise.
pub const DEFAULT_PORT: u16 = 7777;
/// The port browsers join an address without one on
/// ([`HostOptions::web_port`]).
#[cfg(target_arch = "wasm32")]
const DEFAULT_WEB_PORT: u16 = 7778;
/// Characters in a name.
const NAME_LIMIT: usize = 24;
/// Client to server, once: its name. The first of this layer's kinds on the
/// internal reliable lane (`FIRST_KIND` in `ponko_net`); replication's are
/// lower.
const NAME: u8 = 0x40;
/// Server to client: who plays, and which of them the client is.
const PLAYERS: u8 = 0x41;
/// Seconds between two lists sent only for the pings, for up to 32 players.
const PING_EVERY: f64 = 1.0;

/// Someone in the game: a row of [`ctx.net.players()`](super::Networking::players).
///
/// ```
/// use ponko::prelude::*;
/// fn scoreboard(ctx: &mut Ctx) {
///     for (row, p) in ctx.net.players().iter().enumerate() {
///         let you = if p.is_me { " (you)" } else { "" };
///         let line = format!("{}{you}  {} ms", p.name, p.ping_ms);
///         ctx.gfx.draw_text(&line, vec2(0.0, row as f32 * 20.0), 16.0, Color::WHITE);
///     }
/// }
/// # let _ = Game::new("t", 1, 1).system(scoreboard);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NetPlayer {
    /// Who it is: what [`Replicated::owned_by`](super::Replicated::owned_by)
    /// takes, the same on every machine. A player who comes back while the
    /// game runs has the id they had, also after a crash or a restart of
    /// their own program, whatever they call themselves. So what a game
    /// keeps for each player (a score, a color) it keeps by this id.
    pub id: PeerId,
    /// What they are called, different for everyone.
    pub name: String,
    /// The round trip to the host in milliseconds: 0 for the host.
    pub ping_ms: u32,
    /// Whether the game runs on their machine.
    pub is_host: bool,
    /// Whether it is the player at this machine.
    pub is_me: bool,
    /// Whether their machine still loads the level the others go to
    /// ([`Ctx::load_shared_level`](crate::ctx::Ctx::load_shared_level)).
    pub loading: bool,
}

/// Event, on the server only: this player needs a character. It comes when
/// they are in the game, for the host and for a player alone too, and again
/// for everybody when a [level](crate::ctx::Ctx::load_shared_level) begins, so
/// a game spawns its characters here and nowhere else. A player who comes back
/// to a character that [stayed](super::Replicated::stays) gets that one, and
/// no event.
///
/// ```
/// use ponko::net::{Replicated, SpawnPlayer};
/// use ponko::prelude::*;
/// #[derive(Component)]
/// struct Crab;
/// fn spawn_players(ctx: &mut Ctx) {
///     for spawn in ctx.events.read::<SpawnPlayer>() {
///         ctx.commands.spawn((Crab, Replicated::owned_by(spawn.player)));
///     }
/// }
/// # let _ = Game::new("t", 1, 1).sim_system(spawn_players);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct SpawnPlayer {
    /// Who: [`NetPlayer::id`].
    pub player: PeerId,
    /// Their name.
    pub name: String,
}

/// Event: a player is in the game. Every machine gets one for each player,
/// itself and the host included; who joins a running game gets one for each
/// player already there. The server spawns characters on [`SpawnPlayer`].
///
/// ```
/// use ponko::net::PlayerJoined;
/// use ponko::prelude::*;
/// fn greetings(ctx: &mut Ctx) {
///     for joined in ctx.events.read::<PlayerJoined>() {
///         println!("{} joined", joined.name);
///     }
/// }
/// # let _ = Game::new("t", 1, 1).system(greetings);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct PlayerJoined {
    /// Who: [`NetPlayer::id`].
    pub player: PeerId,
    /// Their name.
    pub name: String,
}

/// Event: a player left the game or lost the connection.
///
/// On the server, what was made for them ([`Replicated::owned_by`](super::Replicated::owned_by))
/// is still there while the simulation systems run, and goes at the end of
/// the tick. What is attached to it then goes too, so a system that reads
/// this event can put down what they carried.
///
/// ```
/// use ponko::net::PlayerLeft;
/// use ponko::prelude::*;
/// fn goodbyes(ctx: &mut Ctx) {
///     for left in ctx.events.read::<PlayerLeft>() {
///         println!("{} left", left.name);
///     }
/// }
/// # let _ = Game::new("t", 1, 1).system(goodbyes);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct PlayerLeft {
    /// Who: [`NetPlayer::id`].
    pub player: PeerId,
    /// Their name.
    pub name: String,
}

/// How to host: [`ctx.net.host`](super::Networking::host).
///
/// ```
/// use ponko::net::HostOptions;
/// let friends = HostOptions::new().name("Mara").players(4).code();
/// # let _ = friends;
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct HostOptions {
    pub(crate) players: usize,
    pub(crate) name: String,
    pub(crate) port: u16,
    pub(crate) web_port: Option<u16>,
    pub(crate) code: bool,
    pub(crate) nearby: Option<bool>,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl HostOptions {
    /// Up to 4 players, on UDP port 7777, joined by this machine's address.
    pub fn new() -> Self {
        Self {
            players: 4,
            name: String::new(),
            port: DEFAULT_PORT,
            web_port: None,
            code: false,
            nearby: None,
        }
    }

    /// The most players, the host included (2 to 1025).
    pub fn players(mut self, players: usize) -> Self {
        self.players = players;
        self
    }

    /// The host's own name in [`players`](super::Networking::players).
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// The UDP port to listen on (0: any free one).
    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Browsers can join too, over WebSocket on this TCP port.
    pub fn web_port(mut self, port: u16) -> Self {
        self.web_port = Some(port);
        self
    }

    /// Others join with a short code ([`ctx.net.code()`](super::Networking::code))
    /// instead of an address, through the lobby server named with
    /// [`Game::lobby`](crate::game::Game::lobby): it works from home networks,
    /// where nobody can reach this machine directly. Needs the `lobby`
    /// feature.
    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    /// Whether others on the local network find the game in their
    /// [`games_nearby`](super::Networking::games_nearby). A game joined by an
    /// address is found unless this says `false`; one with a
    /// [`code`](Self::code) only if this says `true`, and anybody on the
    /// network can join it then, without knowing the code.
    pub fn nearby(mut self, found: bool) -> Self {
        self.nearby = Some(found);
        self
    }
}

/// What changed in the list of players, for the game's events.
enum Change {
    Joined(PeerId, String),
    Left(PeerId, String),
    Host(HostChanged),
}

/// Event, on every machine: the host is gone and another player hosts now
/// ([`Replication::when_the_host_leaves`](super::Replication::when_the_host_leaves)).
/// On that player's machine [`is_server`](super::Networking::is_server) is
/// true from this frame on.
///
/// The host is always [`PeerId::HOST`], so two players changed places: the
/// new host got that id, and the last one has the new host's if they come
/// back. What a game keeps by id moves along with [`id_now`](Self::id_now):
///
/// ```
/// use ponko::net::{HostChanged, PeerId};
/// use ponko::prelude::*;
/// use std::collections::HashMap;
///
/// struct Scores(HashMap<PeerId, u32>);
///
/// fn keep_scores(ctx: &mut Ctx) {
///     for changed in ctx.events.read::<HostChanged>().to_vec() {
///         let scores = ctx.world.resource_mut::<Scores>();
///         scores.0 = scores.0.drain().map(|(id, n)| (changed.id_now(id), n)).collect();
///     }
/// }
/// # let _ = Game::new("t", 1, 1).sim_system(keep_scores);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct HostChanged {
    /// The id the new host had until now.
    pub was: PeerId,
    /// What they are called.
    pub name: String,
}

impl HostChanged {
    /// The id now of the player who had `id` until now.
    #[must_use]
    pub fn id_now(&self, id: PeerId) -> PeerId {
        next_host::swapped(id, self.was)
    }
}

/// To a client: the number of the world it plays in from now on.
const WORLD: u8 = 0x42;
/// To the server: what the player shows that world ([`player_key`]).
const KEY: u8 = 0x43;

/// Who a thing of a save belongs to, in words that still mean the same
/// player in another session.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Owner {
    /// The player at the server's own machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    host: bool,
    /// Tells players apart: their [key](player_key) in this world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    /// What they were called, to tell two games on one machine apart.
    #[serde(default)]
    name: String,
}

/// Which of `owners` each of `players` (who, their key and name) is. A
/// player is one of them at most, and nobody is two players.
pub(crate) fn who_is_who(owners: &[Owner], players: &[(PeerId, Option<&str>, &str)]) -> Vec<(Owner, PeerId)> {
    let mut found: Vec<(Owner, PeerId)> = Vec::new();
    let same_key = |o: &Owner, key: Option<&str>| key.is_some() && o.key.as_deref() == key;
    // The surest first: a player may have changed their name, and somebody
    // else may host the save now.
    for sure in 0..4 {
        for owner in owners {
            for &(peer, key, name) in players {
                let fits = match sure {
                    0 => same_key(owner, key) && owner.name == name,
                    1 => same_key(owner, key) && owner.host && peer == PeerId::HOST,
                    2 => same_key(owner, key),
                    _ => owner.host && peer == PeerId::HOST,
                };
                if fits && !found.iter().any(|(o, p)| o == owner || *p == peer) {
                    found.push((owner.clone(), peer));
                }
            }
        }
    }
    found
}

/// A client's list from the server: which one it is, and every player.
#[derive(serde::Serialize, serde::Deserialize)]
struct List {
    you: PeerId,
    /// The ids new hosts had, one for each change of host.
    hosts: Vec<PeerId>,
    players: Vec<(PeerId, String, u32, bool, bool)>,
}

/// A room being opened or entered at the lobby server.
#[cfg(feature = "lobby")]
struct Room {
    lobby: super::lobby::LobbyClient,
    /// The most players, if this machine hosts it.
    host: Option<usize>,
    /// The code typed in, if it joins.
    code: String,
    /// A game played alone goes on until the room is there.
    alone: bool,
}

/// The session of a game started from its menu, and who is in it.
#[derive(Default)]
pub(crate) struct Session {
    /// This player's name, as given.
    name: String,
    /// Who this player is, once it was needed.
    me: Option<Me>,
    players: Vec<NetPlayer>,
    /// What everyone who was in this game was called last.
    names: BTreeMap<PeerId, String>,
    /// The number of the world played in, on the server; made when needed.
    world: Option<Key>,
    /// Told to these clients.
    told_world: BTreeMap<PeerId, u64>,
    /// What everyone who was in this world showed it, as a save keeps it.
    keys: BTreeMap<PeerId, String>,
    /// The link of each player but the host, to notice a new one.
    links: BTreeMap<PeerId, u64>,
    /// Server: who this player is in the world, as clients prove it.
    my_key: Option<internal::PlayerKey>,
    /// The hosts before and after this one.
    hosts: next_host::Hosts,
    /// Clients that said their name and aren't let in yet.
    waiting: BTreeMap<PeerId, String>,
    changes: Vec<Change>,
    /// The level each player was given a character in.
    placed: BTreeMap<PeerId, u32>,
    /// The link a client said its name on.
    greeted: Option<u64>,
    next_pings: f64,
    /// Left, and not playing alone either.
    idle: bool,
    /// The host has no player of its own (a dedicated server).
    pub(crate) dedicated: bool,
    failed: Option<String>,
    code: Option<String>,
    /// Hosting: others on the local network may find it.
    listed: bool,
    /// What was joined, for the sentences.
    target: String,
    /// The lobby server ([`Game::lobby`](crate::game::Game::lobby)).
    pub(crate) lobby_addr: Option<String>,
    #[cfg(feature = "lobby")]
    room: Option<Room>,
}

/// A name as others may see it: one line, of printable characters, not too
/// long.
fn clean(name: &str) -> String {
    one_line(name, NAME_LIMIT)
}

/// `name`, or the first of `name 2`, `name 3`... that nobody has.
fn unique(name: &str, players: &[NetPlayer]) -> String {
    let taken = |n: &str| players.iter().any(|p| p.name.to_lowercase() == n.to_lowercase());
    if name.is_empty() {
        let free = (1..).map(|n| format!("Player {n}")).find(|n| !taken(n));
        return free.unwrap_or_default();
    }
    if !taken(name) {
        return name.to_string();
    }
    let free = (2..).map(|n| format!("{name} {n}")).find(|n| !taken(n));
    free.unwrap_or_default()
}

/// Why a session ended or never began, for a player to read. `why` is the
/// endpoint's reason.
fn sentence(why: &str, target: &str, was_in: bool) -> String {
    if why.contains("host is full") {
        "This game is full.".into()
    } else if why.contains("version mismatch") {
        "The host plays another version of the game.".into()
    } else if why.contains("timed out") && !was_in {
        let at = if target.is_empty() {
            String::new()
        } else {
            format!(" at {target}")
        };
        format!("No game answers{at}. Check the address and your internet connection.")
    } else if why.contains("peer disconnected") || why.contains("left the lobby room") {
        "The host ended the game.".into()
    } else {
        "The connection to the host was lost.".into()
    }
}

/// Why replication refused this game.
fn refused(why: &str) -> String {
    if why.contains("ticks a second") {
        why.into()
    } else {
        "The host plays another version of the game.".into()
    }
}

impl Session {
    pub(crate) fn players(&self) -> &[NetPlayer] {
        &self.players
    }

    pub(crate) fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Whether others on the local network may find the game this machine
    /// hosts.
    pub(crate) fn is_listed(&self) -> bool {
        self.listed
    }

    /// Whether no game runs here: between games, or while one is entered.
    pub(crate) fn is_away(&self) -> bool {
        #[cfg(feature = "lobby")]
        if let Some(room) = &self.room {
            return !room.alone;
        }
        self.idle
    }

    /// Whether the lobby server hasn't let us into a room yet.
    fn is_entering(&self) -> bool {
        #[cfg(feature = "lobby")]
        return self.room.is_some();
        #[cfg(not(feature = "lobby"))]
        false
    }

    /// Forgets the session, keeping what outlives it.
    pub(crate) fn clear(&mut self) {
        *self = Self {
            name: std::mem::take(&mut self.name),
            me: self.me.take(),
            dedicated: self.dedicated,
            lobby_addr: self.lobby_addr.take(),
            ..Self::default()
        };
    }

    pub(crate) fn leave(&mut self) {
        self.clear();
        self.idle = true;
    }

    pub(crate) fn host(&mut self, options: &HostOptions) -> Result<Option<NetMessages>, Error> {
        if !(2..=1025).contains(&options.players) {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!("HostOptions::players: {} players; give 2 to 1025", options.players),
            ));
        }
        self.name.clone_from(&options.name);
        // Alone until now: the same player goes on, under this name.
        self.players.retain(|p| p.is_me);
        let name = clean(&self.name);
        if let Some(me) = self.players.first_mut().filter(|_| !name.is_empty()) {
            me.name = name;
        }
        self.listed = options.nearby.unwrap_or(!options.code);
        if options.code {
            self.open_room(Some(options.players), "")?;
            return Ok(None);
        }
        let clients = options.players - 1;
        let mut net = NetMessages::host(("0.0.0.0", options.port), clients).map_err(for_player)?;
        if let Some(port) = options.web_port {
            net = net.accept_web(("0.0.0.0", port)).map_err(for_player)?;
        }
        Ok(Some(net))
    }

    pub(crate) fn join(&mut self, to: &str, name: &str) -> Result<Option<NetMessages>, Error> {
        let to = to.trim();
        self.name = name.into();
        self.target = to.into();
        if to.is_empty() {
            return Err(Error::new(
                ErrorKind::Invalid,
                "Type the code or the address of a game.",
            ));
        }
        if to.starts_with("ws://") || to.starts_with("wss://") {
            let net = NetMessages::join_web(to).map_err(|_| cant_find(to))?;
            return Ok(Some(net));
        }
        if to.contains(['.', ':']) || to.eq_ignore_ascii_case("localhost") {
            let has_port = to.rsplit_once(':').is_some_and(|(host, port)| {
                port.parse::<u16>().is_ok() && (!host.contains(':') || host.ends_with(']'))
            });
            #[cfg(not(target_arch = "wasm32"))]
            let net = if has_port {
                NetMessages::join(to)
            } else {
                NetMessages::join((to.trim_matches(['[', ']']), DEFAULT_PORT))
            };
            #[cfg(target_arch = "wasm32")]
            let net = if has_port {
                NetMessages::join_web(&format!("ws://{to}"))
            } else {
                NetMessages::join_web(&format!("ws://{to}:{DEFAULT_WEB_PORT}"))
            };
            let net = net.map_err(|_| cant_find(to))?;
            return Ok(Some(net));
        }
        let code: String = to.chars().filter(|c| c.is_alphanumeric()).collect();
        self.open_room(None, &code.to_uppercase())?;
        Ok(None)
    }

    /// Before a client's endpoint is polled: it knows who this player is.
    pub(crate) fn introduce(&mut self, net: &mut NetMessages, storage: &mut Storage) {
        if !net.is_host() {
            net.identify(|| self.my_secret(storage));
        }
    }

    fn my_secret(&mut self, storage: &mut Storage) -> Key {
        self.me.get_or_insert_with(|| Me::new(storage)).secret
    }

    #[cfg(not(feature = "lobby"))]
    fn open_room(&mut self, _host: Option<usize>, _code: &str) -> Result<(), Error> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "Playing with a code needs ponko's `lobby` feature.",
        ))
    }

    #[cfg(feature = "lobby")]
    fn open_room(&mut self, host: Option<usize>, code: &str) -> Result<(), Error> {
        use super::lobby::LobbyClient;
        let Some(addr) = self.lobby_addr.clone() else {
            return Err(Error::new(
                ErrorKind::Invalid,
                "Playing with a code needs a lobby server: name it with Game::lobby(\"host:port\").",
            ));
        };
        #[cfg(target_arch = "wasm32")]
        let addr = {
            let page = web_sys::window().and_then(|w| w.location().protocol().ok());
            internal::lobby_in_a_browser(&addr, page.as_deref() == Some("https:"))
        };
        let lobby = if addr.starts_with("ws://") || addr.starts_with("wss://") {
            LobbyClient::join_web(&addr)
        } else {
            LobbyClient::join(&*addr)
        };
        let mut lobby = lobby.map_err(|_| Error::new(ErrorKind::Network, NO_LOBBY))?;
        let asked = match host {
            Some(players) => lobby.create_room(players as u16),
            None => lobby.join_room(code),
        };
        asked.map_err(|_| Error::new(ErrorKind::Network, NO_LOBBY))?;
        self.room = Some(Room {
            lobby,
            host,
            code: code.into(),
            alone: host.is_some() && !self.idle,
        });
        Ok(())
    }

    /// Every frame: the endpoint, once the lobby server let us into the room.
    #[cfg(feature = "lobby")]
    pub(crate) fn enter_room(&mut self) -> Option<NetMessages> {
        use super::lobby::{LobbyError, LobbyEvent};
        let room = self.room.as_mut()?;
        let _ = room.lobby.poll();
        let mut entered = None;
        let mut failed = None;
        while let Some(event) = room.lobby.next_event() {
            match event {
                LobbyEvent::Joined(info) => {
                    entered = Some(info.code);
                    break;
                }
                LobbyEvent::Refused(why) => {
                    failed = Some(match why {
                        LobbyError::RoomNotFound => format!("There is no game with the code {}.", room.code),
                        LobbyError::RoomFull => "This game is full.".into(),
                        LobbyError::ServerFull | LobbyError::TooManyConnections | LobbyError::RateLimited => {
                            "The game server is busy. Try again in a moment.".into()
                        }
                        why => format!("The game server refused: {why}."),
                    });
                }
                LobbyEvent::Disconnected(_) => failed = Some(NO_LOBBY.into()),
                _ => {}
            }
        }
        if let Some(code) = entered {
            let room = self.room.take()?;
            let net = match room.host {
                Some(players) => NetMessages::host_relay(room.lobby, players - 1),
                None => NetMessages::join_relay(room.lobby),
            };
            match net {
                Ok(net) => {
                    self.code = Some(code);
                    return Some(net);
                }
                Err(e) => failed = Some(format!("The game server can't carry this game: {e}.")),
            }
        }
        if let Some(why) = failed {
            if self.is_away() {
                self.leave();
            }
            self.room = None;
            self.failed = Some(why);
        }
        None
    }

    /// A game begins: this player is in it, or on the way.
    pub(crate) fn begin(&mut self) {
        self.idle = false;
        self.failed = None;
    }

    /// No game began, and why.
    pub(crate) fn refuse(&mut self, why: &str) {
        self.failed = Some(why.into());
    }

    /// Where the session is, over `messages`; `replication`: whether it is
    /// used, joined, and why it was refused.
    pub(crate) fn status(&self, messages: Option<&NetMessages>, replication: (bool, bool, Option<&str>)) -> NetStatus {
        if let Some(why) = &self.failed {
            return NetStatus::Failed(why.clone());
        }
        if self.is_moving() {
            return NetStatus::Connecting;
        }
        let Some(messages) = messages else {
            return if self.is_entering() {
                NetStatus::Connecting
            } else {
                NetStatus::Offline
            };
        };
        let (active, joined, error) = replication;
        if messages.is_host() {
            let players = if active {
                self.players.len()
            } else {
                usize::from(!self.dedicated) + messages.connected_peers()
            };
            let me = usize::from(!self.dedicated);
            return NetStatus::Online {
                players: players.max(me),
            };
        }
        if let Some(why) = error {
            return NetStatus::Failed(refused(why));
        }
        match messages.ended() {
            Some(None) => NetStatus::Offline,
            Some(Some(why)) if messages.host_said_why() => NetStatus::Failed(why.into()),
            Some(Some(why)) => NetStatus::Failed(sentence(why, &self.target, self.greeted.is_some())),
            None if !messages.is_connected(PeerId::HOST) => NetStatus::Connecting,
            None if active && (!joined || self.players.is_empty()) => NetStatus::Connecting,
            None => NetStatus::Online {
                players: self.players.len().max(2),
            },
        }
    }

    /// Every frame, after the endpoint was polled: names and lists, and the
    /// events for what changed.
    pub(crate) fn update(
        &mut self,
        messages: Option<&mut NetMessages>,
        replication: &Replication,
        now: f64,
        events: &mut Events,
    ) {
        let replicated = replication.is_active();
        match messages {
            Some(m) if m.is_host() => {
                let ready = |peer| !replicated || replication.is_ready(peer);
                self.update_host(m, ready, |peer| replication.place_of(peer), now);
                if replication.goes_on() {
                    self.write_will(m);
                }
            }
            Some(m) => {
                self.update_client(m);
                self.go_on(m, now, replication.can_take_over());
                if m.link_of(PeerId::HOST).is_none() && !self.is_moving() {
                    // Nobody left: this player did, or the host.
                    self.players.clear();
                }
            }
            // A game played alone has its one player.
            None if replicated && !self.is_away() && !self.dedicated => _ = self.add_me(),
            None => {}
        }
        self.tell(events);
    }

    /// Server, after [`update`](Self::update): who begins in a level gets the
    /// character a save kept for them, or the game is asked for one.
    pub(crate) fn place_players(&mut self, replication: &mut Replication, world: &mut World, events: &mut Events) {
        for p in &self.players {
            let key = self.keys.get(&p.id).map(String::as_str);
            if key.is_none() && !p.is_host && replication.keeps_things() {
                continue; // one of them may be theirs: they say so in a moment
            }
            if let (_, Some(level)) = replication.place_of(p.id)
                && self.placed.insert(p.id, level) != Some(level)
                && !replication.welcome_back((p.id, key, &p.name), world)
            {
                events.send(SpawnPlayer {
                    player: p.id,
                    name: p.name.clone(),
                });
            }
        }
    }

    /// `peer` as a save says it, also after they left.
    pub(crate) fn owner(&self, peer: PeerId) -> Option<Owner> {
        let host = peer == PeerId::HOST;
        let name = self.names.get(&peer);
        (host || name.is_some()).then(|| Owner {
            host,
            key: self.keys.get(&peer).cloned(),
            name: name.cloned().unwrap_or_default(),
        })
    }

    /// Which of `owners` is in the game, as whom.
    pub(crate) fn who_is_who(&self, owners: &[Owner]) -> Vec<(Owner, PeerId)> {
        let key = |id| self.keys.get(&id).map(String::as_str);
        let mut players: Vec<_> = self.players.iter().map(|p| (p.id, key(p.id), &*p.name)).collect();
        if !self.dedicated && !players.iter().any(|p| p.0 == PeerId::HOST) {
            players.push((PeerId::HOST, key(PeerId::HOST), ""));
        }
        who_is_who(owners, &players)
    }

    /// Server: the number of this world, to keep in its saves.
    pub(crate) fn world(&mut self, storage: &mut Storage) -> String {
        let world = *self.world.get_or_insert_with(internal::secret);
        if !self.dedicated && !self.keys.contains_key(&PeerId::HOST) {
            let mine = internal::player_key(&self.my_secret(storage), &world);
            self.my_key = Some(mine);
            self.keys.insert(PeerId::HOST, player_key::to_text(&mine));
        }
        player_key::to_text(&world)
    }

    /// Server: the world is one of a save, with this number. Everybody shows
    /// it their key, unless they did.
    pub(crate) fn enter_world(&mut self, world: &str, storage: &mut Storage) {
        let world = player_key::from_text(world);
        if world.is_none() || self.world != world {
            self.world = world;
            self.told_world.clear();
            self.keys.clear();
        }
        self.world(storage);
    }

    fn add(&mut self, id: PeerId, name: String, is_me: bool) {
        self.changes.push(Change::Joined(id, name.clone()));
        self.names.insert(id, name.clone());
        self.players.push(NetPlayer {
            id,
            name,
            ping_ms: 0,
            is_host: id == PeerId::HOST,
            is_me,
            loading: false,
        });
    }

    fn remove(&mut self, id: PeerId) {
        if let Some(at) = self.players.iter().position(|p| p.id == id) {
            let gone = self.players.remove(at);
            self.changes.push(Change::Left(id, gone.name));
            self.placed.remove(&id);
        }
    }

    /// The player at this machine, on the server.
    fn add_me(&mut self) -> bool {
        let new = !self.players.iter().any(|p| p.is_me);
        if new {
            let name = unique(&clean(&self.name), &self.players);
            self.add(PeerId::HOST, name, true);
        }
        new
    }

    fn update_host(
        &mut self,
        m: &mut NetMessages,
        ready: impl Fn(PeerId) -> bool,
        place: impl Fn(PeerId) -> (bool, Option<u32>),
        now: f64,
    ) {
        let world = *self.world.get_or_insert_with(|| m.world());
        m.set_world(world);
        let mut changed = !self.dedicated && self.add_me();
        // Gone, or back on a new link before anyone noticed.
        let gone: Vec<PeerId> = self
            .links
            .iter()
            .filter(|&(&peer, &link)| m.link_of(peer) != Some(link))
            .map(|(&peer, _)| peer)
            .collect();
        for peer in gone {
            self.links.remove(&peer);
            self.waiting.remove(&peer);
            changed |= self.players.iter().any(|p| p.id == peer);
            self.remove(peer);
        }
        while let Some((peer, bytes)) = m.next_session() {
            if bytes.first() == Some(&NAME)
                && !self.links.contains_key(&peer)
                && let Some(link) = m.link_of(peer)
            {
                self.links.insert(peer, link);
                self.waiting.insert(peer, clean(&String::from_utf8_lossy(&bytes[1..])));
            } else if bytes.first() == Some(&KEY) {
                m.take_key(peer, &bytes[1..]);
            }
        }
        for (&peer, &link) in &self.links {
            if let Some(key) = m.who(peer) {
                self.keys.entry(peer).or_insert_with(|| player_key::to_text(&key));
                continue;
            }
            if self.told_world.get(&peer) == Some(&link) {
                continue;
            }
            let bytes = [&[WORLD], world.as_slice()].concat();
            if m.send_internal(peer, true, bytes).is_ok() {
                self.told_world.insert(peer, link);
            }
        }
        let admitted: Vec<PeerId> = self.waiting.keys().copied().filter(|&p| ready(p)).collect();
        for peer in admitted {
            let name = self.waiting.remove(&peer).unwrap_or_default();
            changed = true;
            if !self.is_back(peer) {
                let name = unique(&name, &self.players);
                self.add(peer, name, false);
            }
        }
        changed |= self.miss(now);
        for p in &mut self.players {
            let loading = !place(p.id).0;
            changed |= std::mem::replace(&mut p.loading, loading) != loading;
        }
        if changed || now >= self.next_pings {
            self.next_pings = now + PING_EVERY * (self.players.len() as f64 / 32.0).ceil().max(1.0);
            for p in &mut self.players {
                p.ping_ms = m.ping_ms(p.id);
            }
            self.send_list(m);
        }
    }

    fn send_list(&self, m: &mut NetMessages) {
        let mut list = List {
            you: PeerId::HOST,
            hosts: self.hosts.swaps.clone(),
            players: self
                .players
                .iter()
                .map(|p| (p.id, p.name.clone(), p.ping_ms, p.is_host, p.loading))
                .collect(),
        };
        for p in self.players.iter().filter(|p| !p.is_me) {
            list.you = p.id;
            let mut bytes = vec![PLAYERS];
            if rmp_serde::encode::write(&mut bytes, &list).is_ok() {
                let _ = m.send_internal(p.id, true, bytes);
            }
        }
    }

    fn update_client(&mut self, m: &mut NetMessages) {
        let link = m.link_of(PeerId::HOST);
        if link.is_some() && link != self.greeted {
            let mut bytes = vec![NAME];
            bytes.extend_from_slice(clean(&self.name).as_bytes());
            if m.send_internal(PeerId::HOST, true, bytes).is_ok() {
                self.greeted = link;
            }
        }
        while let Some((_, bytes)) = m.next_session() {
            if let Some((&WORLD, world)) = bytes.split_first()
                && let Ok(world) = Key::try_from(world)
            {
                if let Some(key) = m.show_key(&world) {
                    let _ = m.send_internal(PeerId::HOST, true, [&[KEY], key.as_slice()].concat());
                }
                continue;
            }
            let Some((&PLAYERS, list)) = bytes.split_first() else {
                if let Some((&next_host::WILL, will)) = bytes.split_first() {
                    self.hear_will(will);
                }
                continue;
            };
            let Ok(list) = rmp_serde::from_slice::<List>(list) else {
                continue;
            };
            self.hear_hosts(list.hosts);
            let gone: Vec<PeerId> = self
                .players
                .iter()
                .map(|p| p.id)
                .filter(|id| !list.players.iter().any(|p| p.0 == *id))
                .collect();
            for id in gone {
                self.remove(id);
            }
            for (id, name, ping_ms, is_host, loading) in list.players {
                if !self.players.iter().any(|p| p.id == id) {
                    self.add(id, clean(&name), id == list.you);
                }
                if let Some(p) = self.players.iter_mut().find(|p| p.id == id) {
                    p.ping_ms = ping_ms;
                    p.is_host = is_host;
                    p.loading = loading;
                }
            }
        }
    }
}

#[cfg(feature = "lobby")]
const NO_LOBBY: &str = "The game server doesn't answer. Check your internet connection.";

/// `e` as a sentence for the player, without the hint for the developer:
/// `Port 7777 is in use: another copy of the game may be running.`
fn for_player(e: Error) -> Error {
    let message = e.message().split(" (").next().unwrap_or_default();
    let mut chars = message.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    Error::new(e.kind(), format!("{first}{}.", chars.as_str()))
}

fn cant_find(to: &str) -> Error {
    Error::new(
        ErrorKind::Network,
        format!("Can't find {to}. Check the address and your internet connection."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_knows_its_players_by_their_keys_whatever_they_are_called() {
        let owner = |host, key: &str, name: &str| Owner {
            host,
            key: Some(key.into()),
            name: name.into(),
        };
        let (a, jo, mo) = (
            owner(true, "a", "Ana"),
            owner(false, "j", "Jo"),
            owner(false, "j", "Mo"),
        );
        let save = [a.clone(), jo.clone(), mo.clone()];
        let (host, one, two) = (PeerId::HOST, PeerId::from_bits(1), PeerId::from_bits(2));
        let who = |players: &[_]| who_is_who(&save, players);
        // Somebody else called Jo is not Jo, and Jo is Jo with another name.
        assert_eq!(who(&[(one, Some("x"), "Jo"), (two, None, "Jo")]), []);
        assert_eq!(who(&[(one, Some("j"), "Jojo")]), [(jo.clone(), one)]);
        // Two games on one machine: each by its name.
        let both = who(&[(one, Some("j"), "Mo"), (two, Some("j"), "Jo")]);
        assert_eq!(both, [(jo.clone(), two), (mo, one)]);
        // Jo hosts Ana's save: Ana finds her character when she joins.
        let jo_hosts = who(&[(host, Some("j"), "Jo"), (one, Some("a"), "Ana")]);
        assert_eq!(jo_hosts, [(a.clone(), one), (jo, host)]);
        // Somebody new hosts it.
        assert_eq!(who(&[(host, Some("n"), "Nil")]), [(a, host)]);
    }

    #[test]
    fn names_are_one_short_line_and_nobody_shares_one() {
        assert_eq!(clean("  Mara\n\t the \u{202e}Crab\0 "), "Mara the Crab");
        assert_eq!(clean(&"x".repeat(100)).len(), NAME_LIMIT);
        let mut s = Session::default();
        for (id, name) in [(0, "Mara"), (1, "mara"), (2, ""), (3, "")] {
            let name = unique(name, &s.players);
            s.add(PeerId::from_bits(id), name, false);
        }
        let names: Vec<&str> = s.players.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Mara", "mara 2", "Player 1", "Player 2"]);
    }
}
