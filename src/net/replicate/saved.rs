//! A game that is played together goes on from a save: beside the world, a
//! save slot says whose each thing is and which shared level it was made in.

use std::collections::{BTreeMap, BTreeSet};

use ponko_ecs::{Entity, World};
use serde::{Deserialize, Serialize};

use super::level::{hash_of, shared_things};
use super::{Inner, Replicated, Replication, ReplicationRole};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::WorldHierarchy;
use crate::level_began::LevelWhy;
use crate::net::players::{Owner, Session, who_is_who};
use crate::net::{PeerId, SpawnPlayer};
use crate::storage::MULTIPLAYER;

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
    /// Its owner's character.
    #[serde(default)]
    character: bool,
    /// Switched off until its player is back.
    #[serde(default)]
    asleep: bool,
}

impl Thing {
    /// Whether it is in the game only while its player is.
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
    /// The world's number, which its players show their keys to.
    #[serde(default)]
    world: String,
    things: Vec<Thing>,
}

/// Everybody's character, and the things of a save whose player isn't in
/// the game.
#[derive(Default)]
pub(super) struct Returning {
    waiting: Vec<Thing>,
    /// Also of players who left, if it stayed.
    pub(super) characters: BTreeMap<PeerId, Entity>,
}

impl Returning {
    /// Of the things `new` in the world, the first one made for a player who
    /// has no character is that.
    pub(super) fn follow(&mut self, new: &[Entity], world: &World) {
        for &e in new {
            let Some(mark) = world.get::<Replicated>(e) else {
                continue;
            };
            let Some(peer) = mark.made_for.filter(|_| mark.owner == mark.made_for) else {
                continue;
            };
            let earlier = |(&other, r): (&Entity, &Replicated)| !new.contains(&other) || r.made.0 <= mark.made.0;
            if !self.character(peer, world).is_some_and(earlier) {
                self.characters.insert(peer, e);
            }
        }
    }

    /// `peer`'s character, while it is in the world and theirs.
    fn character<'a>(&'a self, peer: PeerId, world: &'a World) -> Option<(&'a Entity, &'a Replicated)> {
        let e = self.characters.get(&peer)?;
        let mark = world.get::<Replicated>(*e)?;
        (mark.owner == Some(peer) && mark.made_for == Some(peer)).then_some((e, mark))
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
        let number = self.net.session.world(&mut self.storage);
        let mut saved = inner.saved(&mut self.world, &self.net.session);
        saved.world = number;
        serde_json::to_value(saved).ok()
    }

    /// Replaces the world with a save slot's. In a game that is played
    /// together everybody goes there: to the level it was made in, with its
    /// shared things as they were, each player with the character they had.
    pub(crate) fn go_on_from(&mut self, save: &serde_json::Value) -> Result<(), Error> {
        let level = self.replace_world_of_all(save)?;
        self.saved_levels_began(&level.unwrap_or_default(), LevelWhy::FromSave);
        Ok(())
    }

    /// Gives the shared level of the save, if it has one.
    fn replace_world_of_all(&mut self, save: &serde_json::Value) -> Result<Option<String>, Error> {
        if !self.net.replication.is_active() {
            return self.replace_world(save).map(|()| None);
        }
        if self.net.messages.as_ref().is_some_and(|m| !m.is_host()) {
            let why =
                "only the server loads a save, and takes the others along: return early unless ctx.net.is_server()";
            return Err(Error::new(ErrorKind::Invalid, why));
        }
        let saved: Option<Saved> = match save.get(MULTIPLAYER) {
            Some(saved) => Some(ponko_base::floats::read(saved).map_err(|e| Error::from(e).context(MULTIPLAYER))?),
            None => None,
        };
        if !self.net.is_server() {
            if saved.is_none() {
                return self.replace_world(save).map(|()| None);
            }
            let why =
                "this save is of a game with players: call ctx.net.host or ctx.net.play_offline before loading it";
            return Err(Error::new(ErrorKind::Invalid, why));
        }
        let saved = saved.unwrap_or_default();
        self.net
            .replication
            .follow_session(self.net.messages.as_ref(), &mut self.world, false);
        let path = saved.level.clone();
        let level = match &path {
            Some(path) => Some(self.level_file(path)?),
            None => None,
        };
        self.replace_world(save)?;
        // A character asked for before the load would be one too many.
        self.events.forget::<SpawnPlayer>();
        self.net.session.enter_world(&saved.world, &mut self.storage);
        if let Some(inner) = &mut self.net.replication.inner {
            inner.go_on(saved, level, &mut self.world, &self.net.session);
        }
        self.dress_replicas();
        Ok(path)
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
        let who = |peer: PeerId| session.owner(peer);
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
                let character = r.owner.and_then(|o| self.returning.characters.get(&o));
                things.push(Thing {
                    entity: e.to_bits(),
                    character: character == Some(&e),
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
            world: String::new(),
            things,
        }
    }

    /// Server: the world is a save's now.
    fn go_on(&mut self, saved: Saved, level: Option<LevelFile>, world: &mut World, session: &Session) {
        let (path, hash) = level.as_ref().map_or(("", 0), |l| (l.path.as_str(), l.hash));
        self.new_level(path, hash);
        let here = session.who_is_who(&owners(&saved.things));
        for thing in saved.things {
            self.give(thing, world, &here);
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
    /// `here` says who is.
    fn give(&mut self, mut thing: Thing, world: &mut World, here: &[(Owner, PeerId)]) {
        let who = |owner: &Owner| here.iter().find(|(o, _)| o == owner).map(|(_, peer)| *peer);
        let e = Entity::from_bits(thing.entity);
        if !world.is_alive(e) {
            return;
        }
        let made_for = thing.made_for.as_ref().and_then(who);
        let mut owner = thing.owner.as_ref().and_then(who);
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
        if let Some(peer) = owner.filter(|_| thing.character) {
            self.returning.characters.insert(peer, e);
        }
        let prefab = thing.prefab.as_ref().map_or(0, |path| {
            let at = self.looks.prefabs.iter().position(|p| p == path);
            if at.is_none() && self.broken.insert(path.clone()) {
                ponko_base::say!(Warn, "a thing of the save is of the prefab {path}, which the Replication doesn't declare any more: the others see it without its look");
            }
            at.map_or(0, |at| at as u16 + 1)
        });
        world.insert(
            e,
            Replicated {
                owner,
                made_for,
                made: super::Made(0),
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

/// Everybody `things` belong to, once each.
fn owners(things: &[Thing]) -> Vec<Owner> {
    let mut all: Vec<Owner> = Vec::new();
    for owner in things.iter().flat_map(|t| [&t.owner, &t.made_for]).flatten() {
        if !all.contains(owner) {
            all.push(owner.clone());
        }
    }
    all
}

impl Replication {
    /// Server: whether a save's things wait for players who aren't there.
    pub(crate) fn keeps_things(&self) -> bool {
        self.inner.as_ref().is_some_and(|i| !i.returning.waiting.is_empty())
    }

    /// Server: `player` (who, their key and name) begins in this level: they
    /// get what a save kept for them. Whether they have a character then: of
    /// the save, or one that stayed when they left.
    pub(crate) fn welcome_back(&mut self, player: (PeerId, Option<&str>, &str), world: &mut World) -> bool {
        let Some(inner) = &mut self.inner else {
            return false;
        };
        if inner.returning.character(player.0, world).is_some() {
            return true;
        }
        let waiting = std::mem::take(&mut inner.returning.waiting);
        let owners: Vec<Owner> = owners(&waiting);
        let here = who_is_who(&owners, &[player]);
        for thing in waiting {
            if here.iter().any(|(owner, _)| thing.owner.as_ref() == Some(owner)) {
                inner.give(thing, world, &here);
            } else {
                inner.returning.waiting.push(thing);
            }
        }
        inner.returning.character(player.0, world).is_some()
    }
}
