//! `ctx.net.games_nearby()`: the games on the local network, and this
//! machine's own among them for the others.

use super::{NetMessages, PeerId, Replication};
use crate::error::{Error, ErrorKind};
use ponko_net::internal::nearby;

/// A game on the local network: a row of
/// [`ctx.net.games_nearby()`](super::Networking::games_nearby).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NearbyGame {
    /// What its host is called.
    pub name: String,
    /// Who plays in it now, and how many can.
    pub players: usize,
    /// The most players.
    pub max_players: usize,
    /// The way there and back in milliseconds.
    pub ping_ms: u32,
    /// Whether it is the same version of the game as this one: another one
    /// can't be joined.
    pub same_version: bool,
    /// What to give [`ctx.net.join`](super::Networking::join).
    pub address: String,
}

impl NearbyGame {
    /// Whether this player can join: the same version, and a place is free.
    #[must_use]
    pub fn can_join(&self) -> bool {
        self.same_version && self.players < self.max_players
    }
}

/// What this machine looks for and offers.
#[derive(Debug, Default)]
pub(crate) struct Nearby {
    /// The number of this game.
    game: u64,
    /// Which build this is, once it was needed.
    version: Option<u64>,
    games: Vec<NearbyGame>,
    finder: Option<nearby::Finder>,
    host: Option<nearby::Host>,
    /// Hosting, and no port was free to be found on.
    tried: bool,
}

impl Nearby {
    /// What the game is called, on every machine.
    pub(crate) fn name(&mut self, name: &str) {
        self.game = nearby::game_number(name);
    }

    pub(crate) fn games(&self) -> &[NearbyGame] {
        &self.games
    }

    pub(crate) fn look(&mut self, on: bool) -> Result<(), Error> {
        if !on {
            self.finder = None;
            self.games.clear();
        } else if cfg!(target_arch = "wasm32") {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "A browser can't look for games on the local network.",
            ));
        } else if self.finder.is_none() {
            self.finder = Some(nearby::Finder::open()?);
        }
        Ok(())
    }

    /// Every frame: asks who is there, and answers for the game `session`
    /// hosts over `messages`, if it may be found.
    pub(crate) fn update(
        &mut self,
        messages: Option<&NetMessages>,
        replication: &Replication,
        session: &super::players::Session,
    ) {
        if let Some(finder) = &mut self.finder
            && finder.poll(self.game)
        {
            let version = *self.version.get_or_insert_with(|| replication.version());
            self.games.clear();
            self.games.extend(finder.games().iter().map(|found| NearbyGame {
                name: found.offer.name.clone(),
                players: found.offer.players.into(),
                max_players: found.offer.max_players.into(),
                ping_ms: found.ping.as_millis() as u32,
                same_version: found.offer.version == version,
                address: found.to.clone(),
            }));
        }
        let hosted = messages.filter(|m| m.is_host() && session.is_listed());
        let Some(m) = hosted else {
            self.host = None;
            self.tried = false;
            return;
        };
        if self.host.is_none() && !self.tried {
            self.tried = true;
            self.host = nearby::Host::open();
        }
        let Some(host) = &mut self.host else { return };
        let version = *self.version.get_or_insert_with(|| replication.version());
        host.poll(self.game, || {
            let players = session.players();
            let name = players.iter().find(|p| p.id == PeerId::HOST).map(|p| p.name.clone());
            nearby::Offer {
                version,
                players: players.len() as u16,
                max_players: (m.max_clients() + usize::from(name.is_some())) as u16,
                name: name.unwrap_or_else(|| "Server".into()),
                port: m.local_addr().map_or(0, |a| a.port()),
                code: session.code().unwrap_or_default().into(),
            }
        });
    }
}
