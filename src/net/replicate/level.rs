//! Levels everybody plays: one call on the server takes all players to a
//! level, and the things marked [`Shared`] in its file are the server's from
//! then on.

use ponko_ecs::{Component, Entity, World};

use super::{Fnv, Inner, Replicated, Replication, ReplicationRole, wire};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::events::Events;
use crate::net::{NetMessages, NetStatus, PeerId, SpawnPlayer};

/// In a level's file, or ticked in the editor's inspector: this thing is the
/// same for every player, and the server decides about it (a door, a chest,
/// a crab that walks). Every machine has it from its own copy of the file, so
/// nothing is sent for it until one of its replicated components changes.
/// What isn't marked (the ground, the scenery) is each machine's own.
///
/// ```json
/// "Shared": {}
/// ```
///
/// It works in levels loaded with [`Ctx::load_shared_level`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Shared {}

/// Event, on every machine: the players are in the level, and the round
/// begins. The level itself was there before: for what it needs (the ways of
/// the enemies, the camera) there is
/// [`Game::on_level`](crate::game::Game::on_level).
///
/// ```
/// use ponko::net::LevelStarted;
/// use ponko::prelude::*;
/// fn banner(ctx: &mut Ctx) {
///     for level in ctx.events.read::<LevelStarted>() {
///         println!("now playing {}", level.path);
///     }
/// }
/// # let _ = Game::new("t", 1, 1).system(banner);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct LevelStarted {
    /// The level's file, as given to [`Ctx::load_shared_level`].
    pub path: String,
}

/// When a level begins for the players who are ready
/// ([`Replication::level_start`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelStart {
    /// At once; who needs longer comes in later.
    AtOnce,
    /// Once everybody has loaded it, but after this many seconds in any
    /// case. The default, with 10.
    WhenAllReady(f32),
}

/// The level being played.
#[derive(Default)]
pub(super) struct Level {
    /// Counts the levels of this session; 0: none was shared yet.
    pub(super) number: u32,
    /// Empty: no shared level.
    path: String,
    hash: u64,
    /// Server: the players were let into it.
    started: bool,
    /// Server: when it starts whoever is missing, on the session's clock.
    deadline: f64,
    /// Client: it was announced and isn't loaded.
    pending: bool,
    /// Client: it hasn't started here.
    loading: bool,
}

impl Level {
    /// The level everybody plays, if there is one.
    pub(super) fn shared_path(&self) -> Option<&str> {
        (!self.path.is_empty()).then_some(&self.path)
    }
}

/// A level's file, whatever its line ends, and the ids of the `things`
/// shared in it, which its prefabs may add to: both sides must have the same.
pub(super) fn hash_of(text: &str, things: &[Entity]) -> u64 {
    let mut h = Fnv::new();
    for e in things {
        h.u64(e.to_bits());
    }
    for line in text.lines() {
        h.str(line);
    }
    h.0
}

/// Whether a level's name can only mean one of the game's own files.
fn is_plain(path: &str) -> bool {
    !path.starts_with('/') && !path.contains([':', '\\']) && !path.split('/').any(|part| part == "..")
}

/// What the level's file marks as shared, in an order every machine agrees
/// on: entities keep their ids from the file.
pub(super) fn shared_things(world: &mut World) -> Vec<Entity> {
    let mut things = Vec::new();
    world
        .query::<(Entity, &Shared)>()
        .include_disabled()
        .for_each(|(e, _)| things.push(e));
    things.sort_unstable_by_key(|e| e.to_bits());
    things
}

impl Replication {
    /// When a level loaded with [`Ctx::load_shared_level`] begins: once
    /// everybody is there, for at most 10 seconds, unless said otherwise.
    ///
    /// ```
    /// use ponko::net::{LevelStart, Replication};
    /// let race = Replication::new().level_start(LevelStart::WhenAllReady(30.0));
    /// # let _ = race;
    /// ```
    #[must_use]
    pub fn level_start(mut self, start: LevelStart) -> Self {
        self.declare().level_start = start;
        self
    }

    /// Whether players are being taken to a level that hasn't begun here.
    pub(crate) fn is_level_loading(&self) -> bool {
        self.inner.as_ref().is_some_and(|i| match i.role {
            ReplicationRole::Client => i.level.loading,
            ReplicationRole::Server => !i.level.path.is_empty() && !i.level.started,
            ReplicationRole::Off => false,
        })
    }

    /// Server: whether `peer` has loaded the level, and its number once it
    /// began: where the character of `peer` belongs. 0 in a game without
    /// shared levels.
    pub(crate) fn place_of(&self, peer: PeerId) -> (bool, Option<u32>) {
        let Some(inner) = &self.inner else {
            return (true, Some(0));
        };
        let there = peer == PeerId::HOST || inner.server.clients.get(&peer).is_some_and(|c| c.entered);
        let begun = inner.level.started || inner.level.path.is_empty();
        (there, (there && begun).then_some(inner.level.number))
    }
}

/// # Playing over the network
impl Ctx {
    /// Server: takes every player to the level in `assets/<path>`, and those
    /// who join later start in it. Every machine loads the file itself (as
    /// [`load_scene`](Self::load_scene) does: what was in the world goes),
    /// and what is marked [`Shared`] in it is the server's. When the level
    /// begins ([`Replication::level_start`]), each player gets a new
    /// [`SpawnPlayer`]. In a game played alone it is an ordinary load.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// fn exit(ctx: &mut Ctx) {
    ///     # let all_at_the_exit = true;
    ///     if ctx.net.is_server() && all_at_the_exit {
    ///         ctx.load_shared_level("levels/two.json").expect("the level");
    ///     }
    /// }
    /// # let _ = exit;
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`load_scene`](Self::load_scene), with nothing changed for
    /// anybody, and [`ErrorKind::Invalid`] on a machine that isn't the
    /// server. A player without the file, or with another version of it,
    /// leaves the game with a sentence that names it.
    pub fn load_shared_level(&mut self, path: &str) -> Result<(), Error> {
        if !self.net.replication.is_active() {
            return self.load_scene(path);
        }
        if !self.net.is_server() {
            // Also a host whose code the lobby server hasn't sent yet.
            let why = match self.net.status() {
                NetStatus::Connecting => {
                    "still connecting, so this machine isn't the server (yet): load the level once ctx.net.status() is Online, or, to host with a code, load it first and call ctx.net.host after that"
                }
                _ => "only the server changes the level: return early unless ctx.net.is_server()",
            };
            return Err(Error::new(ErrorKind::Invalid, why).with_path(path));
        }
        // In setup, or right after `host`, no tick has said so yet.
        self.net
            .replication
            .follow_session(self.net.messages.as_ref(), &mut self.world, false);
        let (_, text) = self.assets.read_text(path)?;
        self.load_scene(path)?;
        // A character asked for before the load would be one too many.
        self.events.forget::<SpawnPlayer>();
        let things = shared_things(&mut self.world);
        if let Some(inner) = &mut self.net.replication.inner {
            inner.begin_level(path, hash_of(&text, &things), &things, &mut self.world);
        }
        self.dress_replicas();
        Ok(())
    }

    /// Client: loads the level the server announced. Called at the start of
    /// a frame, so a frame that says "loading" was shown before.
    pub(crate) fn enter_shared_level(&mut self) {
        self.follow_host();
        let Some(inner) = &mut self.net.replication.inner else {
            return;
        };
        if !std::mem::take(&mut inner.level.pending) {
            return;
        }
        let (path, hash) = (inner.level.path.clone(), inner.level.hash);
        inner
            .client
            .leave_level(&mut self.world, inner.inputs.as_deref_mut(), &mut inner.looks.gone);
        self.dress_replicas();
        if !path.is_empty()
            && let Err(why) = self.load_level_of_host(&path, hash)
        {
            ponko_base::say!(Warn, "{why}");
            self.net.fail(&why);
            return;
        }
        let things = if path.is_empty() {
            Vec::new()
        } else {
            shared_things(&mut self.world)
        };
        if let Some(inner) = &mut self.net.replication.inner {
            inner
                .client
                .begin_level(inner.level.number, &things, &inner.kinds, inner.stride, &mut self.world);
            for &e in &things {
                inner.looks.take_server_only(&mut self.world, e);
            }
            inner.looks.arrived.extend(&things);
            let mut ready = vec![wire::IN_LEVEL];
            ready.extend_from_slice(&inner.level.number.to_le_bytes());
            if let Some(m) = &mut self.net.messages {
                let _ = m.send_internal(PeerId::HOST, true, ready);
            }
        }
        self.dress_replicas();
    }

    /// Loads the host's level from this machine's files, or says why it
    /// can't, for the player.
    fn load_level_of_host(&mut self, path: &str, hash: u64) -> Result<(), String> {
        let missing = || format!("The host plays the level {path}, which this copy of the game doesn't have.");
        if !is_plain(path) {
            return Err(missing());
        }
        let (_, text) = self.assets.read_text(path).map_err(|_| missing())?;
        self.load_scene(path)
            .map_err(|e| format!("The level {path} couldn't be loaded: {}", e.message()))?;
        if hash_of(&text, &shared_things(&mut self.world)) != hash {
            return Err(format!("The level {path} is not the same as the host's."));
        }
        Ok(())
    }
}

impl Inner {
    /// Server: the world is the level `path` now, with `things` shared.
    pub(super) fn begin_level(&mut self, path: &str, hash: u64, things: &[Entity], world: &mut World) {
        self.new_level(path, hash);
        for (id, &e) in things.iter().enumerate() {
            let mark = Replicated {
                id: Some(id as u32),
                ..Replicated::new()
            };
            world.insert(e, mark);
        }
        self.server.begin_level(things, &self.kinds, self.stride, world);
        self.looks.arrived.extend(things);
    }

    pub(super) fn new_level(&mut self, path: &str, hash: u64) {
        self.returning = super::saved::Returning::default();
        let wait = match self.level_start {
            LevelStart::AtOnce => 0.0,
            LevelStart::WhenAllReady(seconds) => f64::from(seconds.max(0.0)),
        };
        self.level_tick = 0;
        self.level = Level {
            number: self.level.number + 1,
            path: path.into(),
            hash,
            started: false,
            deadline: self.time.ticks + wait,
            ..Level::default()
        };
        let interest = self.interest.clone().map(crate::net::parts::Interest::new);
        self.server.restart(interest);
        for &peer in self.server.clients.keys() {
            if let Some(i) = &mut self.inputs {
                i.forget(peer);
            }
        }
    }

    /// Server: the game replaced the world by itself. A level that was
    /// shared isn't there any more.
    pub(super) fn left_level(&mut self) {
        if !self.level.path.is_empty() {
            self.new_level("", 0);
        }
    }

    /// Server, every tick: tells clients which level is played, and begins
    /// it once they are there.
    pub(super) fn direct_level(&mut self, mut endpoint: Option<&mut NetMessages>, events: &mut Events) {
        let level = &mut self.level;
        let mut waits = false;
        for (&peer, conn) in self.server.clients.iter_mut().filter(|(_, c)| c.ready) {
            if conn.told != Some(level.number) {
                conn.told = Some(level.number);
                conn.started = level.number == 0;
                conn.entered = level.number == 0;
                if level.number > 0
                    && let Some(m) = endpoint.as_deref_mut()
                {
                    let mut said = vec![wire::LEVEL];
                    said.extend_from_slice(&level.number.to_le_bytes());
                    said.extend_from_slice(&level.hash.to_le_bytes());
                    said.extend_from_slice(level.path.as_bytes());
                    let _ = m.send_internal(peer, true, said);
                }
            }
            waits |= !conn.entered;
        }
        if level.number == 0 {
            return;
        }
        if !level.started && (!waits || self.time.ticks >= level.deadline) {
            level.started = true;
            if !level.path.is_empty() {
                events.send(LevelStarted {
                    path: level.path.clone(),
                });
            }
        }
        let Some(m) = endpoint.filter(|_| level.started) else {
            return;
        };
        for (&peer, conn) in &mut self.server.clients {
            if conn.entered && !conn.started {
                conn.started = true;
                let mut said = vec![wire::LEVEL_STARTS];
                said.extend_from_slice(&level.number.to_le_bytes());
                let _ = m.send_internal(peer, true, said);
            }
        }
    }

    /// Server: `peer` has loaded level `number`. An older one doesn't count:
    /// it was told the newest already.
    pub(super) fn is_in_level(&mut self, peer: PeerId, number: &[u8]) {
        if number != self.level.number.to_le_bytes() {
            return;
        }
        if let Some(hz) = self.server.enter(peer, self.stride)
            && let Some(inputs) = &mut self.inputs
        {
            inputs.joined(peer, hz, self.time);
        }
    }

    /// Client: the server said which level is played.
    pub(super) fn told_level(&mut self, said: &[u8]) {
        let (Some(number), Some(hash)) = (
            said.get(..4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes),
            said.get(4..12).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes),
        ) else {
            return;
        };
        let path = String::from_utf8_lossy(&said[12..]).into_owned();
        self.level = Level {
            number,
            loading: !path.is_empty(),
            path,
            hash,
            pending: true,
            ..Level::default()
        };
    }

    /// Client: the level begins.
    pub(super) fn level_starts(&mut self, number: &[u8], events: &mut Events) {
        if number == self.level.number.to_le_bytes() && std::mem::take(&mut self.level.loading) {
            events.send(LevelStarted {
                path: self.level.path.clone(),
            });
        }
    }

    /// Client: a level was announced and isn't loaded: what the server says
    /// is about things that aren't here yet.
    pub(super) fn is_between_levels(&self) -> bool {
        self.level.pending
    }

    /// Client: the level it plays, whose things are all here.
    pub(super) fn level_here(&self) -> Option<&str> {
        let there = self.client.joined && !self.level.pending && !self.level.loading;
        there.then_some(&self.level.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_one_of_the_games_own_files() {
        assert!(is_plain("levels/two.json") && is_plain("a..b.json"));
        for bad in [
            "/etc/passwd",
            "../two.json",
            "levels/../../x",
            "C:\\x.json",
            "http://x/y",
        ] {
            assert!(!is_plain(bad), "{bad}");
        }
    }

    #[test]
    fn line_ends_dont_make_a_level_another_one() {
        assert_eq!(hash_of("{\n}\n", &[]), hash_of("{\r\n}\r\n", &[]));
        assert_ne!(hash_of("{ }", &[]), hash_of("{  }", &[]));
    }
}
