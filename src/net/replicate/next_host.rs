//! A client becomes the server: the game goes on when its host leaves
//! ([`Replication::when_the_host_leaves`]).

use ponko_ecs::{Entity, World};

use super::client::Kept;
use super::{Inner, Made, Replicated, Replication, ReplicationRole};
use crate::ctx::Ctx;
#[allow(unused_imports)] // for the documentation
use crate::net::HostChanged;
use crate::net::players::swapped;
use crate::net::{PeerId, SpawnPlayer};

/// What becomes of the game when the player who hosts it leaves, or their
/// machine is lost ([`Replication::when_the_host_leaves`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostLeft {
    /// It is over for everybody. The default.
    #[default]
    GameEnds,
    /// Another player's machine is the server from then on.
    NextPlayerHosts,
}

impl Replication {
    /// What becomes of the game when the host leaves or is lost.
    ///
    /// With [`HostLeft::NextPlayerHosts`] one of the others hosts, and all go
    /// on in the same level with everything that is replicated, each with
    /// their character. What only the server had (a timer, the way a monster
    /// was going) is gone: the game makes it anew on [`HostChanged`].
    ///
    /// It works for a game with a code, and for one by address among players
    /// on one local network, whose games learn each other's addresses there.
    /// Players who came by address from further away are not told any, so the
    /// game is over for them.
    ///
    /// ```
    /// use ponko::net::{HostLeft, Replication};
    /// let replication = Replication::new().when_the_host_leaves(HostLeft::NextPlayerHosts);
    /// # let _ = replication;
    /// ```
    #[must_use]
    pub fn when_the_host_leaves(mut self, then: HostLeft) -> Self {
        self.declare().host_left = then;
        self
    }

    /// Whether the game goes on without its host.
    pub(crate) fn goes_on(&self) -> bool {
        let inner = self.inner.as_ref();
        inner.is_some_and(|i| i.host_left == HostLeft::NextPlayerHosts)
    }

    /// Client: whether everything is here that a server needs.
    pub(crate) fn can_take_over(&self) -> bool {
        self.goes_on() && self.inner.as_ref().is_some_and(|i| i.level_here().is_some())
    }

    /// Client: between two hosts (`moving`) all stays as it was, until the
    /// next one is there and says hello.
    pub(crate) fn hold(&mut self, moving: bool, connected: bool) {
        if let Some(inner) = &mut self.inner {
            inner.held = moving && (inner.held || !connected);
        }
    }

    /// Server: `player` left without having been here: what was made for them
    /// goes with this tick.
    pub(crate) fn left(&mut self, player: PeerId) {
        if let Some(inner) = &mut self.inner {
            inner.leaving.push(player);
        }
    }
}

impl Ctx {
    /// Hosts the game from here on, if this machine is the next one to.
    pub(crate) fn follow_host(&mut self) {
        if !self.net.session.takes_over() {
            return;
        }
        if let Err(why) = self.take_over() {
            ponko_base::say!(Warn, "this machine can't host the game that lost its host: {why}");
            self.net.fail("The host ended the game.");
        }
    }

    fn take_over(&mut self) -> Result<(), String> {
        let now = self.time.elapsed();
        let net = &mut self.net;
        let (Some(m), Some(inner)) = (&mut net.messages, &mut net.replication.inner) else {
            return Err("there is no session".into());
        };
        // The last the host said.
        inner.client_begin(m, &mut self.world, &mut self.events);
        let path = inner.level_here().ok_or("the level isn't loaded")?.to_string();
        let (estate, was) = net.session.inherit(now).ok_or("the host didn't say how")?;
        m.take_over(estate).map_err(|e| e.message().to_string())?;
        let text = match path.is_empty() {
            true => None,
            false => Some(self.assets.read_text(&path).map_err(|e| e.message().to_string())?.1),
        };
        let (kept, ticks) = inner.end_as_client(&mut self.world);
        self.dress_replicas(); // the prefabs among them go
        let mut things = Vec::new();
        if let Some(text) = text {
            self.load_scene(&path).map_err(|e| e.message().to_string())?;
            things = super::level::shared_things(&mut self.world);
            if let Some(inner) = &mut self.net.replication.inner {
                let hash = super::level::hash_of(&text, &things);
                inner.begin_level(&path, hash, &things, &mut self.world);
            }
        } else if let Some(inner) = &mut self.net.replication.inner {
            inner.new_level("", 0);
        }
        // Everybody's character is among what is kept.
        self.events.forget::<SpawnPlayer>();
        let mut there = vec![false; things.len()];
        for thing in &kept {
            let e = match things.get(thing.id as usize) {
                Some(&e) => {
                    there[thing.id as usize] = true;
                    e
                }
                None => self.spawn_kept(thing),
            };
            if let Some(inner) = &mut self.net.replication.inner {
                inner.own(thing, e, was, &mut self.world);
            }
        }
        // Taken away since the level began. With interest it may only have
        // been too far away from here to know: then it is as in the file.
        let knows_all = self
            .net
            .replication
            .inner
            .as_ref()
            .is_some_and(|i| i.interest.is_none());
        for (&e, _) in things.iter().zip(&there).filter(|(_, there)| !**there && knows_all) {
            self.despawn_prefab(e);
        }
        if let Some(inner) = &mut self.net.replication.inner {
            inner.resources.iter_mut().for_each(|r| r.take_over(&mut self.world));
            inner.states.iter_mut().for_each(|(_, s)| s.take_over());
            inner.leaving.push(was);
            inner.level_tick = ticks;
        }
        self.dress_replicas();
        self.net.session.tell(&mut self.events);
        Ok(())
    }

    fn spawn_kept(&mut self, thing: &Kept) -> Entity {
        let looks = self.net.replication.inner.as_ref().map(|i| &i.looks.prefabs);
        let number = usize::from(thing.meta.prefab).checked_sub(1);
        let path = looks.zip(number).and_then(|(l, n)| l.get(n)).cloned();
        match path.map(|path| self.spawn_prefab_as_saved(&path)) {
            Some(Ok(e)) => e,
            // Its file can't be used, which was said when it came.
            Some(Err(_)) | None => self.world.spawn((Replicated::new(),)),
        }
    }
}

impl Inner {
    /// This client's part is over: takes its replicas away and returns what
    /// they were, and how old the level is.
    fn end_as_client(&mut self, world: &mut World) -> (Vec<Kept>, u32) {
        let mut ticks = self.level_tick;
        if let Some(inputs) = &self.inputs {
            inputs.undraw(world);
            if inputs.asks_level() {
                ticks = (inputs.next_time() * self.hz.max(1.0)) as u32;
            }
        }
        let kept = self.client.kept(self.stride);
        self.client
            .reset(world, self.inputs.as_deref_mut(), &mut self.looks.gone);
        self.role = ReplicationRole::Server;
        self.held = false;
        self.mine.clear();
        (kept, ticks)
    }

    /// Server: `e` is `thing`, as the last server had it. The player here had
    /// the id `was`.
    fn own(&mut self, thing: &Kept, e: Entity, was: PeerId, world: &mut World) {
        for (k, kind) in self.kinds.iter().enumerate() {
            if thing.present & (1 << k) == 0 {
                kind.access.remove(world, e);
            } else {
                kind.access
                    .write(world, e, &thing.words[kind.offset..kind.offset + kind.words()]);
            }
        }
        let now = |id| swapped(id, was);
        let marks = thing.meta.marks;
        let made_for = marks.made_for.map(|p| now(p));
        if let (Some(peer), true) = (made_for, marks.character) {
            self.returning.characters.insert(peer, e);
        }
        let id = world.get::<Replicated>(e).and_then(|r| r.id);
        world.insert(
            e,
            Replicated {
                owner: thing.meta.owner.map(|p| now(p)),
                made_for,
                made: Made::now(),
                priority: 1.0,
                global: marks.global,
                stays: marks.stays,
                id,
                prefab: thing.meta.prefab,
            },
        );
    }
}
