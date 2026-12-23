//! A game that is played together goes on from a save: beside the world, a
//! save slot says whose each thing is and which shared level it was made in.

use std::collections::BTreeSet;

use ponko_ecs::{Entity, World};
use serde::{Deserialize, Serialize};

use super::level::{hash_of, shared_things};
use super::{Inner, Replicated, Replication, ReplicationRole};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::WorldHierarchy;
use crate::net::players::Session;
use crate::net::{PeerId, SpawnPlayer};
use crate::storage::MULTIPLAYER;

/// Who a thing belongs to, in words that still mean the same player in
/// another session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Owner {
    Host,
    Player(String),
}

/// A replicated entity of the save.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Thing {
    /// Its bits: [`Entity`]'s own way of saving may write a name.
    entity: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<Owner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made_for: Option<Owner>,
    priority: f32,
    #[serde(default)]
    global: bool,
    #[serde(default)]
    stays: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<String>,
    /// Switched off until its player is back.
    #[serde(default)]
    asleep: bool,
}

impl Thing {
    /// Whether it is a player's character, or another thing that is in the
    /// game only while they are.
    fn is_with_its_player(&self) -> bool {
        self.owner.is_some() && self.owner == self.made_for && !self.stays
    }
}

/// What a save slot says about the players.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// The shared level it was made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<String>,
    things: Vec<Thing>,
}

/// Things of a save whose player isn't in the game, and the players who got
/// a character from it.
#[derive(Default)]
pub(super) struct Returning {
    waiting: Vec<Thing>,
    there: BTreeSet<PeerId>,
}

impl Returning {
    /// `peer` left, and their character with them.
    pub(super) fn left(&mut self, peer: PeerId) {
        self.there.remove(&peer);
    }
}

/// A shared level as its file has it.
struct LevelFile {
    path: String,
    hash: u64,
    /// In a world beside the game's.
    world: World,
    things: Vec<Entity>,
}

impl Ctx {
    /// What a save slot keeps beside the world, on the server.
    pub(crate) fn multiplayer_save(&mut self) -> Option<serde_json::Value> {
        let inner = self.net.replication.inner.as_ref()?;
        if inner.role != ReplicationRole::Server {
            return None;
        }
        let saved = inner.saved(&mut self.world, &self.net.session);
        serde_json::to_value(saved).ok()
    }

    /// Replaces the world with a save slot's. In a game that is played
    /// together everybody goes there: to the level it was made in, with its
    /// shared things as they were, each player with the character they had.
    pub(crate) fn go_on_from(&mut self, save: &serde_json::Value) -> Result<(), Error> {
        if !self.net.replication.is_active() {
            return self.replace_world(save);
        }
        if self.net.messages.as_ref().is_some_and(|m| !m.is_host()) {
            let why =
                "only the server loads a save, and takes the others along: return early unless ctx.net.is_server()";
            return Err(Error::new(ErrorKind::Invalid, why));
        }
        let saved: Option<Saved> = match save.get(MULTIPLAYER) {
            Some(saved) => {
                Some(serde_json::from_value(saved.clone()).map_err(|e| Error::from(e).context(MULTIPLAYER))?)
            }
            None => None,
        };
        if !self.net.is_server() {
            if saved.is_none() {
                return self.replace_world(save);
            }
            let why =
                "this save is of a game with players: call ctx.net.host or ctx.net.play_offline before loading it";
            return Err(Error::new(ErrorKind::Invalid, why));
        }
        let saved = saved.unwrap_or_default();
        self.net
            .replication
            .follow_session(self.net.messages.as_ref(), &mut self.world, false);
        let level = match &saved.level {
            Some(path) => Some(self.level_file(path)?),
            None => None,
        };
        self.replace_world(save)?;
        // A character asked for before the load would be one too many.
        self.events.forget::<SpawnPlayer>();
        if let Some(inner) = &mut self.net.replication.inner {
            inner.go_on(saved, level, &mut self.world, &self.net.session);
        }
        self.dress_replicas();
        Ok(())
    }

    fn level_file(&mut self, path: &str) -> Result<LevelFile, Error> {
        let (mut world, text) = self.level_beside(path)?;
        let things = shared_things(&mut world);
        Ok(LevelFile {
            path: path.into(),
            hash: hash_of(&text, &things),
            world,
            things,
        })
    }
}

impl Inner {
    fn saved(&self, world: &mut World, session: &Session) -> Saved {
        let who = |peer: PeerId| match peer {
            PeerId::HOST => Some(Owner::Host),
            peer => session.name_of(peer).map(|name| Owner::Player(name.into())),
        };
        let mut things: Vec<Thing> = self.returning.waiting.clone();
        things.retain(|t| world.is_alive(Entity::from_bits(t.entity)));
        let waiting: BTreeSet<u64> = things.iter().map(|t| t.entity).collect();
        world
            .query::<(Entity, &Replicated)>()
            .include_disabled()
            .for_each(|(e, r)| {
                if waiting.contains(&e.to_bits()) {
                    return;
                }
                let prefab = usize::from(r.prefab).checked_sub(1);
                things.push(Thing {
                    entity: e.to_bits(),
                    owner: r.owner.and_then(who),
                    made_for: r.made_for.and_then(who),
                    priority: r.priority,
                    global: r.global,
                    stays: r.stays,
                    prefab: prefab.and_then(|n| self.looks.prefabs.get(n)).cloned(),
                    asleep: false,
                });
            });
        things.sort_unstable_by_key(|t| t.entity);
        Saved {
            level: self.level.shared_path().map(str::to_string),
            things,
        }
    }

    /// Server: the world is a save's now.
    fn go_on(&mut self, saved: Saved, level: Option<LevelFile>, world: &mut World, session: &Session) {
        let (path, hash) = level.as_ref().map_or(("", 0), |l| (l.path.as_str(), l.hash));
        self.new_level(path, hash);
        for thing in saved.things {
            self.give(thing, world, |owner| session.who_is(owner_name(owner)));
        }
        let Some(level) = level else { return };
        for (id, &e) in level.things.iter().enumerate() {
            // What isn't in the save is gone, and is taken off the others.
            if world.get::<super::Shared>(e).is_none() {
                continue;
            }
            if world.get::<Replicated>(e).is_none() {
                world.insert(e, Replicated::new());
            }
            if let Some(mark) = world.get_mut::<Replicated>(e) {
                mark.id = Some(id as u32);
            }
            self.looks.arrived.push(e);
        }
        // As the file has them: the others start from there.
        self.server
            .begin_level(&level.things, &self.kinds, self.stride, &level.world);
    }

    /// Server: marks a thing of a save as whose it was, or keeps it for a
    /// player who isn't there.
    fn give(&mut self, mut thing: Thing, world: &mut World, who: impl Fn(&Owner) -> Option<PeerId>) {
        let e = Entity::from_bits(thing.entity);
        if !world.is_alive(e) {
            return;
        }
        let made_for = thing.made_for.as_ref().and_then(&who);
        let mut owner = thing.owner.as_ref().and_then(&who);
        let away = thing.owner.is_some() && owner.is_none();
        if away && thing.is_with_its_player() {
            if !thing.asleep && !world.is_disabled(e) {
                thing.asleep = true;
                world.set_disabled(e, true);
            }
            self.returning.waiting.push(thing);
            return;
        }
        if std::mem::take(&mut thing.asleep) {
            world.set_disabled(e, false);
        }
        if away && !thing.stays {
            // As if they had left: it goes back.
            owner = made_for;
        }
        if let Some(peer) = owner.filter(|_| thing.is_with_its_player()) {
            self.returning.there.insert(peer);
        }
        let prefab = thing.prefab.as_ref().map_or(0, |path| {
            let at = self.looks.prefabs.iter().position(|p| p == path);
            if at.is_none() && self.broken.insert(path.clone()) {
                eprintln!("ponko: a thing of the save is of the prefab {path}, which the Replication doesn't declare any more: the others see it without its look");
            }
            at.map_or(0, |at| at as u16 + 1)
        });
        world.insert(
            e,
            Replicated {
                owner,
                made_for,
                priority: thing.priority,
                global: thing.global,
                stays: thing.stays,
                id: None,
                prefab,
            },
        );
        if away && thing.stays {
            self.returning.waiting.push(thing);
        }
    }
}

fn owner_name(owner: &Owner) -> Option<&str> {
    match owner {
        Owner::Host => None,
        Owner::Player(name) => Some(name),
    }
}

impl Replication {
    /// Server: `peer`, called `name`, begins in this level: they get what a
    /// save kept for them. Whether that includes a character.
    pub(crate) fn welcome_back(&mut self, peer: PeerId, name: &str, world: &mut World) -> bool {
        let Some(inner) = &mut self.inner else {
            return false;
        };
        let is_theirs = |owner: &Owner| match owner {
            Owner::Host => peer == PeerId::HOST,
            Owner::Player(n) => n == name,
        };
        let waiting = std::mem::take(&mut inner.returning.waiting);
        for thing in waiting {
            if thing.owner.as_ref().is_some_and(is_theirs) {
                inner.give(thing, world, |o| is_theirs(o).then_some(peer));
            } else {
                inner.returning.waiting.push(thing);
            }
        }
        inner.returning.there.contains(&peer)
    }
}
