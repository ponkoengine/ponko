//! `ctx.net`: the one place a game's networking lives.

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::players::Session;
use super::{HostOptions, LinkQuality, Lockstep, LockstepState, NetMessages, NetPlayer, PeerId, Replication};
use crate::error::{Error, ErrorKind};
use crate::events::Events;
use ponko_ecs::World;

/// Where a game's connection is, whichever model it uses:
/// [`ctx.net.status()`](Networking::status), for a menu.
///
/// ```
/// use ponko::net::NetStatus;
///
/// fn line(status: &NetStatus) -> String {
///     match status {
///         NetStatus::Offline => "Not connected".into(),
///         NetStatus::Connecting => "Connecting...".into(),
///         NetStatus::Online { players } => format!("{players} players"),
///         NetStatus::Failed(why) => why.clone(),
///         _ => String::new(),
///     }
/// }
/// assert_eq!(line(&NetStatus::Online { players: 2 }), "2 players");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum NetStatus {
    /// No session: a single-player game, or one that left.
    #[default]
    Offline,
    /// Waiting for the host's answer, or (lockstep) for the players.
    Connecting,
    /// In a session.
    Online {
        /// How many play, this player included.
        players: usize,
    },
    /// The session couldn't start or ended, and why, as a sentence for the
    /// player: no such code, the game is full, the host left, another
    /// version of the game.
    Failed(String),
}

/// What a player feels of the connection: [`ctx.net.feel()`](Networking::feel).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NetFeel {
    /// The round trip to the host, in milliseconds.
    pub ping_ms: u32,
    /// How long ago the others were where they are drawn
    /// ([`Replication::interpolated`]), in milliseconds.
    pub others_late_ms: u32,
    /// How often the server put this player's own things elsewhere than
    /// they were predicted, each second.
    pub corrections_per_second: f32,
}

/// All of a game's networking: `ctx.net`. Two models keep a game in step,
/// over what the fields here hold:
///
/// | Field | What | Driven by the engine |
/// |---|---|---|
/// | [`replication`](Self::replication) | A server owns the world and its clients see it ([`Replication`]), over `messages`; off unless [`Game::replication`](crate::game::Game::replication) gave one | Every simulation tick: takes what arrived before the systems, sends after them |
/// | [`lockstep`](Self::lockstep) | Every machine runs the whole game from the same inputs ([`Lockstep`]); offline unless [`Game::lockstep`](crate::game::Game::lockstep) gave one | Every simulation tick waits for all inputs, then checks the worlds |
/// | [`messages`](Self::messages) | The transport under replication, and your own packets ([`NetMessages`]) from [`Game::messages`](crate::game::Game::messages) | Polled once per frame before any system (once per tick headless), also while paused |
///
/// [`status`](Self::status) says where the connection is, whichever is used.
/// A single-player game has an offline `lockstep`, no `messages` and
/// replication off, and pays nothing for them.
///
/// ```
/// use ponko::net::*;
/// use ponko::prelude::*;
/// use std::time::Duration;
///
/// // Two games in one process; over a network it's NetMessages::host / join.
/// let mut ends = NetMessages::loopback(2);
/// let (guest, host) = (ends.pop().unwrap(), ends.pop().unwrap());
/// let host = std::thread::spawn(move || {
///     Game::new("host", 1, 1)
///         .messages(host)
///         .sim_system(|ctx: &mut Ctx| {
///             // The engine polled the endpoint already: read and answer.
///             let messages = ctx.net.messages.as_mut().expect("Game::messages");
///             let mut quit = false;
///             while let Some(event) = messages.next_event() {
///                 match event {
///                     MessageEvent::Message { peer, bytes, .. } => {
///                         messages.send(peer, Lane::Reliable, &bytes).unwrap(); // echo
///                     }
///                     MessageEvent::Disconnected(..) => quit = true,
///                     _ => {}
///                 }
///             }
///             if quit {
///                 ctx.quit();
///             }
///             std::thread::sleep(Duration::from_millis(1)); // headless runs don't pace themselves
///         })
///         .run_headless(5000)
/// });
/// let world = Game::new("guest", 1, 1)
///     .messages(guest)
///     .sim_system(|ctx: &mut Ctx| {
///         let messages = ctx.net.messages.as_mut().expect("Game::messages");
///         let mut echo = None;
///         while let Some(event) = messages.next_event() {
///             match event {
///                 MessageEvent::Connected(host) => messages.send(host, Lane::Reliable, b"hi").unwrap(),
///                 MessageEvent::Message { bytes, .. } => echo = Some(bytes),
///                 MessageEvent::Disconnected(_, why) => panic!("{why}"),
///                 _ => {}
///             }
///         }
///         if let Some(bytes) = echo {
///             messages.disconnect(PeerId::HOST).unwrap();
///             ctx.world.insert_resource(bytes);
///             ctx.quit();
///         }
///         std::thread::sleep(Duration::from_millis(1));
///     })
///     .run_headless(5000);
/// assert_eq!(world.resource::<Vec<u8>>(), b"hi");
/// host.join().unwrap();
/// ```
#[derive(Default)]
pub struct Networking {
    /// The deterministic lockstep session: this player's input out,
    /// everyone's in. Offline (one player) unless the game was given a
    /// session with [`Game::lockstep`](crate::game::Game::lockstep).
    pub lockstep: Lockstep,
    /// The byte-message endpoint, if the game has one
    /// ([`Game::messages`](crate::game::Game::messages), or set it here at any
    /// time, for example from a menu). The engine polls it; systems send and
    /// read [`events`](NetMessages::events). A menu uses
    /// [`host`](Self::host), [`join`](Self::join) and [`leave`](Self::leave).
    pub messages: Option<NetMessages>,
    /// Declared replication ([`Replication`]): marked components of marked
    /// entities kept in step from the server to its clients over
    /// [`messages`](Self::messages). Off unless the game was given one with
    /// [`Game::replication`](crate::game::Game::replication).
    pub replication: Replication,
    /// The game started or joined from here, and who plays.
    pub(crate) session: Session,
    /// The connection played on purpose ([`simulate_link`](Self::simulate_link)).
    link: Option<LinkQuality>,
    /// Corrections counted when the last second began, when that was on the
    /// game's clock, and how many the second before had.
    corrections: (u64, f64, f32),
    /// The games on the local network.
    pub(crate) nearby: super::nearby::Nearby,
    /// What the engine's last poll of `messages` returned, if it failed.
    message_error: Option<Error>,
    /// The game's rollback session ([`start_rollback`](Self::start_rollback)).
    /// Out of here while a tick runs through it.
    pub(crate) rollback: Option<Box<dyn super::RollbackSession>>,
    /// Every player's input for the tick running: a `Vec<I>`.
    rollback_inputs: Option<Box<dyn std::any::Any + Send + Sync>>,
    /// The frame time between the last ticks, for the ones a rollback runs
    /// again.
    pub(crate) frame_times: crate::frame_times::FrameTimes,
    /// A rollback runs a tick again.
    pub(crate) resimulating: bool,
    /// A tick runs through the rollback session (it is out of `rollback`).
    pub(crate) advancing: bool,
}

impl Networking {
    /// Starts a game others can join, with this machine as its server and
    /// this player in it. A game played alone until now goes on, open to
    /// others; one played with others ends first.
    ///
    /// ```
    /// use ponko::net::{HostOptions, NetStatus};
    /// use ponko::prelude::*;
    ///
    /// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     ctx.net.host(HostOptions::new().name("Mara").players(4).port(0)).unwrap();
    ///     assert_eq!(ctx.net.status(), NetStatus::Online { players: 1 });
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// The port is taken, or a code was asked for without a lobby server
    /// ([`Game::lobby`](crate::game::Game::lobby)). The message can be shown
    /// to the player, and [`status`](Self::status) says it too. What goes
    /// wrong later is only in `status`.
    pub fn host(&mut self, options: HostOptions) -> Result<(), Error> {
        if self.messages.is_some() || self.session.is_away() {
            self.leave();
        }
        let begun = self.session.host(&options);
        self.begin_session(begun)
    }

    /// Joins the game at `to`, a room's code or an address, as `name`.
    /// `127.0.0.1`, `play.example.com:7000` and `ws://host:7778` are
    /// addresses; the port is 7777 if none is given. [`status`](Self::status)
    /// says how it goes. A session before it ends.
    ///
    /// ```
    /// use ponko::net::NetStatus;
    /// use ponko::prelude::*;
    ///
    /// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     ctx.net.join("127.0.0.1", "Jo").unwrap();
    ///     assert_eq!(ctx.net.status(), NetStatus::Connecting);
    ///     assert!(ctx.net.join("", "Jo").is_err());
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// As [`host`](Self::host): the address can't be found, or a code was
    /// given without a lobby server.
    pub fn join(&mut self, to: &str, name: &str) -> Result<(), Error> {
        self.leave();
        let begun = self.session.join(to, name);
        self.begin_session(begun)
    }

    /// Starts or stops looking for games on the local network, for
    /// [`games_nearby`](Self::games_nearby). Turn it on while the list is on
    /// the screen: it asks everybody on the network once a second.
    ///
    /// ```
    /// use ponko::net::HostOptions;
    /// use ponko::prelude::*;
    ///
    /// fn join_screen(ctx: &mut Ctx) {
    ///     let _ = ctx.net.look_for_games(true);
    ///     let games = ctx.net.games_nearby().to_vec();
    ///     for (row, game) in games.iter().enumerate() {
    ///         let line = format!("{}  {}/{}", game.name, game.players, game.max_players);
    ///         ctx.gfx.draw_text(&line, vec2(0.0, row as f32 * 20.0), 16.0, Color::WHITE);
    ///     }
    ///     if let Some(game) = games.iter().find(|g| g.can_join())
    ///         && ctx.input.key_pressed(Key::Enter)
    ///     {
    ///         let _ = ctx.net.join(&game.address, "Jo");
    ///         let _ = ctx.net.look_for_games(false);
    ///     }
    /// }
    /// # let _ = Game::new("t", 1, 1).system(join_screen);
    /// ```
    ///
    /// # Errors
    ///
    /// In a browser, which can't, or if this machine has no network.
    pub fn look_for_games(&mut self, on: bool) -> Result<(), Error> {
        self.nearby.look(on)
    }

    /// The games on the local network that others host with
    /// [`host`](Self::host), while this machine
    /// [looks for them](Self::look_for_games): the first ones are there within
    /// a second, and one that ended goes after three or four. Only hosts of
    /// this game are in it, told apart by [`Game::app_id`](crate::game::Game::app_id),
    /// or by the title of a game without one.
    #[must_use]
    pub fn games_nearby(&self) -> &[super::NearbyGame] {
        self.nearby.games()
    }

    fn begin_session(&mut self, begun: Result<Option<NetMessages>, Error>) -> Result<(), Error> {
        match begun {
            Ok(messages) => {
                self.session.begin();
                self.messages = messages;
                Ok(())
            }
            Err(e) => {
                self.session.refuse(e.message());
                Err(e)
            }
        }
    }

    /// Leaves the game, back to the menu: the others hear of it at once,
    /// everything replicated goes, and no server rules run here
    /// ([`is_server`](Self::is_server) is false) until the next
    /// [`host`](Self::host), [`join`](Self::join) or
    /// [`play_offline`](Self::play_offline). A host that leaves ends the game
    /// for everyone. Call it in setup if the game starts in a menu.
    pub fn leave(&mut self) {
        // Dropping the endpoint tells the others.
        self.messages = None;
        if !matches!(self.lockstep.state(), LockstepState::Offline) {
            self.lockstep = Lockstep::default();
        }
        self.replication.end_session();
        self.session.leave();
    }

    /// Server: takes a player out of the game, and shows them `why`, a line
    /// for the player ([`status`](Self::status) on their machine). They can
    /// come back; [`NetPlayer::id`] is the same if they do, so a game that
    /// remembers whom it kicked can do it again on
    /// [`PlayerJoined`](super::PlayerJoined).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// fn kick_idle(ctx: &mut Ctx, idle: ponko::net::PeerId) {
    ///     let _ = ctx.net.kick(idle, "You were away for ten minutes.");
    /// }
    /// # let _ = kick_idle;
    /// ```
    ///
    /// # Errors
    ///
    /// Not on the server, `player` isn't in the game any more, or it is the
    /// player at this machine (who can [`leave`](Self::leave)).
    pub fn kick(&mut self, player: PeerId, why: &str) -> Result<(), Error> {
        let refuse = |why: &str| Err(Error::new(ErrorKind::Invalid, why));
        match &mut self.messages {
            _ if player == PeerId::HOST => refuse("the host can't be kicked: ctx.net.leave() ends the game"),
            Some(messages) if messages.is_host() => messages.disconnect_because(player, why),
            _ => refuse("only the server kicks a player: check ctx.net.is_server()"),
        }
    }

    /// Plays alone: the rules of the server run here, and nobody can join.
    /// A game that never joined one does so from the start, so only a game
    /// that called [`leave`](Self::leave) needs it.
    pub fn play_offline(&mut self) {
        self.leave();
        self.session.begin();
    }

    /// Everyone in the game, the host first and then in the order they came:
    /// the same names on every machine. A game played alone with
    /// [`replication`](Self::replication) has its one player.
    #[must_use]
    pub fn players(&self) -> &[NetPlayer] {
        self.session.players()
    }

    /// The player at this machine, once it is in a game. `None` on a
    /// dedicated server.
    #[must_use]
    pub fn me(&self) -> Option<&NetPlayer> {
        self.players().iter().find(|p| p.is_me)
    }

    /// While players are taken to a level
    /// ([`Ctx::load_shared_level`](crate::ctx::Ctx::load_shared_level)): the
    /// share of them who are there, 0 to 1. `None` once it began. Who still
    /// loads is [`NetPlayer::loading`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// fn loading_screen(ctx: &mut Ctx) {
    ///     if let Some(ready) = ctx.net.level_loading() {
    ///         ctx.gfx.draw_text(format_args!("{:.0}%", ready * 100.0), Vec2::ZERO, 32.0, Color::WHITE);
    ///     }
    /// }
    /// # let _ = Game::new("t", 1, 1).system(loading_screen);
    /// ```
    #[must_use]
    pub fn level_loading(&self) -> Option<f32> {
        self.replication.is_level_loading().then(|| {
            let players = self.players();
            players.iter().filter(|p| !p.loading).count() as f32 / players.len().max(1) as f32
        })
    }

    /// Ends the session here with `why`, a sentence for the player.
    pub(crate) fn fail(&mut self, why: &str) {
        self.leave();
        self.session.refuse(why);
    }

    /// The code others join this game with
    /// ([`HostOptions::code`]), once the lobby server gave one.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.session.code()
    }

    /// Whether this machine decides what happens: it hosts, or the game is
    /// played alone. False on a client, and after [`leave`](Self::leave).
    #[must_use]
    pub fn is_server(&self) -> bool {
        match &self.messages {
            Some(messages) => messages.is_host(),
            None => !self.session.is_away(),
        }
    }

    /// Plays the running game over a bad connection, to feel on one machine
    /// what players will: packets of this machine come late and get lost,
    /// both ways, over whatever it is connected with. It lasts for the games
    /// that follow too, until `None`. Set it on one side: on both, the
    /// delays add up.
    ///
    /// The environment variable `PONKO_NET_LINK=mobile` (or `good`, `wifi`,
    /// `bad`, or `80,30,0.02`: milliseconds of delay and jitter, share lost)
    /// does it in debug builds without a line of code, and the inspector has
    /// it under *Network*.
    ///
    /// ```
    /// use ponko::net::LinkQuality;
    /// use ponko::prelude::*;
    ///
    /// fn debug_keys(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::F9) {
    ///         let on = ctx.net.simulated_link().is_none();
    ///         ctx.net.simulate_link(on.then_some(LinkQuality::MOBILE));
    ///     }
    /// }
    /// # let _ = Game::new("t", 1, 1).system(debug_keys);
    /// ```
    pub fn simulate_link(&mut self, quality: Option<LinkQuality>) {
        self.link = quality;
        self.apply_link();
    }

    /// The connection [`simulate_link`](Self::simulate_link) plays, if any.
    #[must_use]
    pub fn simulated_link(&self) -> Option<LinkQuality> {
        self.link
    }

    fn apply_link(&mut self) {
        if let Some(messages) = &mut self.messages {
            messages.simulate_link(self.link);
        }
        self.lockstep.simulate_link(self.link);
    }

    /// What the player at this machine feels of the connection, for a
    /// debug line. All zero on the server and alone.
    #[must_use]
    pub fn feel(&self) -> NetFeel {
        let ping_ms = self.me().map_or(0, |me| me.ping_ms);
        let past = self.replication.interpolation_delay();
        NetFeel {
            ping_ms,
            others_late_ms: past.map_or(0, |past| (past * 1000.0) as u32 + ping_ms / 2),
            corrections_per_second: self.corrections.2,
        }
    }

    /// Whether `entity` belongs to the player at this machine: the same
    /// question on a client, on the host and alone. For what was spawned in
    /// this tick, from the next one on.
    ///
    /// ```
    /// use ponko::net::Replicated;
    /// use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Crab;
    /// fn paint(ctx: &mut Ctx) {
    ///     for (e, _) in ctx.world.query::<(Entity, &Crab)>().iter() {
    ///         let color = if ctx.net.is_mine(e) { Color::YELLOW } else { Color::WHITE };
    ///         # let _ = color;
    ///     }
    /// }
    /// # let _ = Game::new("t", 1, 1).system(paint);
    /// ```
    #[must_use]
    pub fn is_mine(&self, entity: ponko_ecs::Entity) -> bool {
        self.replication.mine().contains(&entity)
    }

    /// The first thing the player at this machine owns, which is their
    /// character in a game where that is spawned first. `None` before it is
    /// there, and on a dedicated server.
    #[must_use]
    pub fn my_player(&self) -> Option<ponko_ecs::Entity> {
        self.replication.mine().first().copied()
    }

    /// A dedicated server: it has no player of its own in
    /// [`players`](Self::players). [`Game::run_server`](crate::game::Game::run_server)
    /// says so by itself; a test that hosts headless calls this in setup.
    pub fn set_dedicated(&mut self, dedicated: bool) {
        self.session.dedicated = dedicated;
    }

    /// Where the connection is: one answer for a menu, whether the game uses
    /// [`replication`](Self::replication), [`lockstep`](Self::lockstep) or
    /// its own [`messages`](Self::messages). A game that runs lockstep and
    /// messages side by side gets lockstep's.
    ///
    /// ```
    /// # use ponko::net::*;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     assert_eq!(ctx.net.status(), NetStatus::Offline);
    ///     ctx.net.messages = Some(NetMessages::host("127.0.0.1:0", 3).unwrap());
    ///     assert_eq!(ctx.net.status(), NetStatus::Online { players: 1 });
    /// });
    /// ```
    #[must_use]
    pub fn status(&self) -> NetStatus {
        match self.lockstep.state() {
            LockstepState::Connecting => return NetStatus::Connecting,
            LockstepState::Running => {
                return NetStatus::Online {
                    players: self.lockstep.present_players(),
                };
            }
            LockstepState::Lost => {
                let why = self.lockstep.error().unwrap_or("the connection to the host was lost");
                return NetStatus::Failed(why.into());
            }
            // Offline.
            _ => {}
        }
        let replication = &self.replication;
        self.session.status(
            self.messages.as_ref(),
            (replication.is_active(), replication.is_joined(), replication.error()),
        )
    }

    /// Why the engine's last poll of [`messages`](Self::messages) failed, or
    /// `None` if it worked (or there is no endpoint). A socket error, or
    /// `Limit` while thousands of messages wait unread: read
    /// [`NetMessages::events`] every frame. The other peers are served either
    /// way, and the next poll without an error clears it.
    /// [`Game::run_server`](crate::game::Game::run_server) logs it.
    ///
    /// ```
    /// # use ponko::net::*;
    /// # use ponko::prelude::*;
    /// let world = Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     assert!(ctx.net.message_error().is_none());
    /// });
    /// # let _ = world;
    /// ```
    #[must_use]
    pub fn message_error(&self) -> Option<&Error> {
        self.message_error.as_ref()
    }

    /// Starts a rollback session ([`GameRollback`](super::GameRollback)):
    /// from the next tick on, every simulation tick runs through it, and a
    /// late input that differs from the prediction loads the saved state
    /// and runs the simulation systems again. Start it on every peer at the
    /// same tick of the same world (after loading the same level, say). It
    /// replaces a running one; a game uses rollback or
    /// [`lockstep`](Self::lockstep), not both.
    ///
    /// # Panics
    ///
    /// In a simulation system while a session runs: start and stop
    /// sessions in setup or frame systems.
    ///
    /// ```
    /// use ponko::net::GameRollback;
    /// use ponko::prelude::*;
    ///
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.net.start_rollback(GameRollback::<u8>::new(2, 0).input_delay(1));
    ///     assert!(ctx.net.rollback::<u8>().is_some());
    ///     assert!(ctx.net.rollback::<i32>().is_none()); // another input type
    /// });
    /// ```
    pub fn start_rollback<I>(&mut self, session: super::GameRollback<I>)
    where
        I: Clone + PartialEq + Default + Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.not_advancing("start_rollback");
        self.rollback_inputs = Some(super::RollbackSession::new_inputs(&session));
        self.rollback = Some(Box::new(session));
    }

    /// Ends the rollback session, returning it if it had input type `I`.
    /// Ticks run as before it started.
    ///
    /// # Panics
    ///
    /// In a simulation system while a session runs.
    pub fn stop_rollback<I: 'static>(&mut self) -> Option<super::GameRollback<I>> {
        self.not_advancing("stop_rollback");
        self.rollback_inputs = None;
        let session = self.rollback.take()?;
        let any: Box<dyn std::any::Any> = session.into_any();
        any.downcast().ok().map(|b| *b)
    }

    /// The rollback session, if one with input type `I` runs: frame systems
    /// [`set_input`](super::GameRollback::set_input) and carry its packets.
    /// `None` inside simulation systems: the tick is running through it.
    #[must_use]
    pub fn rollback<I: 'static>(&mut self) -> Option<&mut super::GameRollback<I>> {
        self.rollback.as_mut()?.as_any_mut().downcast_mut()
    }

    /// Every player's input for the tick running, by player, in a
    /// simulation system while a rollback session runs: real inputs where
    /// they arrived, predictions where not. `None` without a session (or
    /// with one of another input type).
    #[must_use]
    pub fn rollback_inputs<I: 'static>(&self) -> Option<&[I]> {
        let inputs = self.rollback_inputs.as_ref()?.downcast_ref::<Vec<I>>()?;
        Some(inputs)
    }

    /// Whether the tick running is one a rollback runs again. Sounds are
    /// dropped then by the engine; skip other one-shot output yourself
    /// (rumble, log lines), as it happened the first time. Not particle
    /// bursts and animations: the load took those back, so start them again.
    #[must_use]
    pub fn is_resimulating(&self) -> bool {
        self.resimulating
    }

    #[track_caller]
    fn not_advancing(&self, call: &str) {
        assert!(
            !self.advancing,
            "ctx.net.{call} in a simulation system that a rollback session runs; \
             start and stop sessions in setup or frame systems"
        );
    }

    /// Engine side: where the session's inputs go for the systems.
    pub(crate) fn rollback_inputs_mut(&mut self) -> &mut (dyn std::any::Any + Send + Sync) {
        &mut **self.rollback_inputs.as_mut().expect("a rollback session has inputs")
    }

    /// Start of a simulation tick: replication takes what arrived.
    pub(crate) fn replication_begin_tick(&mut self, world: &mut World, events: &mut Events, tick: u64, hz: f64) {
        if self.replication.is_active() {
            self.replication
                .begin_tick(self.messages.as_mut(), world, events, tick, hz, self.session.is_away());
        }
    }

    /// End of a simulation tick: replication sends.
    pub(crate) fn replication_end_tick(&mut self, world: &mut World) {
        if self.replication.is_active() {
            self.replication.end_tick(self.messages.as_mut(), world);
        }
    }

    /// Once a frame after its ticks: replication shows interpolated values.
    pub(crate) fn replication_frame(&mut self, world: &mut World, alpha: f64) {
        if self.replication.is_active() {
            self.replication.frame(world, alpha);
        }
    }

    /// Once per frame, before any system: polls the message endpoint
    /// (`game_time`: the game's clock, seconds, for
    /// [`NetMessages::game_clock`]) and keeps the list of players.
    pub(crate) fn begin_frame(
        &mut self,
        game_time: f64,
        world: &mut World,
        events: &mut Events,
        storage: &mut crate::storage::Storage,
    ) {
        #[cfg(feature = "lobby")]
        if let Some(messages) = self.session.enter_room() {
            self.messages = Some(messages);
        }
        self.apply_link();
        let corrected = self.replication.client_stats().corrections;
        let (counted, since, _) = self.corrections;
        let seconds = game_time - since;
        if seconds >= 1.0 || corrected < counted {
            let rate = corrected.saturating_sub(counted) as f32 / seconds.max(1.0) as f32;
            self.corrections = (corrected, game_time, rate);
        }
        if let Some(messages) = &mut self.messages {
            self.session.introduce(messages, storage);
        }
        self.message_error = self.messages.as_mut().and_then(|m| m.poll_frame(game_time).err());
        if self.replication.goes_on() && self.messages.as_ref().is_some_and(NetMessages::is_host) {
            self.session.world(storage); // the next host is told who we are
        }
        self.session
            .update(self.messages.as_mut(), &self.replication, game_time, events);
        if self.messages.as_ref().is_none_or(NetMessages::is_host) {
            for player in self.session.missed() {
                self.replication.left(player);
            }
            self.session.place_players(&mut self.replication, world, events);
        }
        self.nearby
            .update(self.messages.as_ref(), &self.replication, &self.session);
        let connected = self.messages.as_ref().is_some_and(|m| m.is_connected(PeerId::HOST));
        self.replication.hold(self.session.is_moving(), connected);
        // Also while the game is paused: leaving from a pause menu clears
        // the world.
        self.replication
            .follow_session(self.messages.as_ref(), world, self.session.is_away());
        if let Some(messages) = &mut self.messages {
            self.replication.go_on_in_a_pause(messages, world, events);
        }
    }
}

impl std::fmt::Debug for Networking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Networking")
            .field("lockstep", &self.lockstep)
            .field("messages", &self.messages.is_some())
            .field("replication", &self.replication.role())
            .finish_non_exhaustive()
    }
}

impl From<Lockstep> for Networking {
    /// A lockstep session and nothing else, as [`Game::lockstep`](crate::game::Game::lockstep) makes.
    fn from(lockstep: Lockstep) -> Self {
        Self {
            lockstep,
            ..Self::default()
        }
    }
}
