//! The game goes on without its host: who hosts next, how the others find
//! them, and who is who then.
//!
//! While the game runs, the host tells everybody what the next one needs
//! ([`Will`]). With a code the lobby server says who hosts once the host is
//! gone, and the players reach each other through it as before. By address the
//! host makes the list, of players on the local network only: nobody is told
//! an address out there.
//!
//! The new host is [`PeerId::HOST`], as every host, and whoever hosted would
//! come back with the id the new host had: the two change places, and all
//! others keep theirs.

use std::collections::{BTreeMap, VecDeque};
use std::hash::Hasher;
use std::net::SocketAddr;

use ponko_net::internal::{Estate, HostEnd, NextHost, PlayerKey, World, is_near};

use super::{Change, HostChanged, Session, player_key};
use crate::events::Events;
use crate::net::{NetMessages, PeerId, PlayerLeft};

/// To a client: what it needs to go on without this host.
pub(super) const WILL: u8 = 0x44;

/// How long the last host is asked whether it is there after all.
const ASK_AGAIN: f64 = 2.5;
/// How long the next host has to answer before the one after it hosts.
const ANSWER: f64 = 6.0;
/// How long the lobby server has to say who hosts.
const LOBBY: f64 = 20.0;
/// How long the others have to find the new host, before they have left.
const REGROUP: f64 = 20.0;
/// Changes of host one session remembers.
const MAX_SWAPS: usize = 1024;

/// What the next host needs to know.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Will {
    world: World,
    known: Vec<(PlayerKey, PeerId)>,
    next_peer: u64,
    clients: usize,
    /// Others on the local network may find the game.
    nearby: bool,
    /// On a local network: who hosts next, and where they are.
    heirs: Vec<(PeerId, SocketAddr)>,
}

/// Where the next host may be.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    At(SocketAddr, f64),
    Me,
}

/// On the way to the next host.
#[derive(Debug, Default)]
struct Moving {
    next: VecDeque<Next>,
    until: f64,
}

/// What a session knows about hosts that come and go.
#[derive(Debug, Default)]
pub(super) struct Hosts {
    /// The ids the new hosts had, one for each change.
    pub(super) swaps: Vec<PeerId>,
    /// A client that heard them once: a longer list is news then.
    heard: bool,
    will: Option<Will>,
    /// Server: what each client was told, by its link.
    told: BTreeMap<PeerId, (u64, u64)>,
    moving: Option<Moving>,
    /// This machine is to host, as soon as the frame allows it.
    takes_over: bool,
    /// New host: the others, who may still come, and until when.
    expected: BTreeMap<PeerId, f64>,
    /// New host: who didn't come.
    missed: Vec<PeerId>,
}

/// `id`, after the player `was` became the host.
pub(crate) fn swapped(id: PeerId, was: PeerId) -> PeerId {
    if id == was {
        PeerId::HOST
    } else if id == PeerId::HOST {
        was
    } else {
        id
    }
}

impl Session {
    pub(crate) fn is_moving(&self) -> bool {
        self.hosts.moving.is_some()
    }

    /// Whether this machine hosts from now on: once.
    pub(crate) fn takes_over(&mut self) -> bool {
        std::mem::take(&mut self.hosts.takes_over)
    }

    /// Who was in the game with the last host and didn't come to this one.
    pub(crate) fn missed(&mut self) -> Vec<PeerId> {
        std::mem::take(&mut self.hosts.missed)
    }

    /// Server: tells the clients what the next host needs, where it changed.
    pub(super) fn write_will(&mut self, m: &mut NetMessages) {
        let mut estate = m.estate();
        if let Some(me) = self.my_key {
            estate.known.push((me, PeerId::HOST));
        }
        let by_lobby = m.moves_host();
        let near: Vec<(PeerId, SocketAddr)> = self
            .players
            .iter()
            .filter(|p| !p.is_me && !by_lobby)
            .filter_map(|p| Some((p.id, m.near(p.id)?)))
            .collect();
        // Who plays on the host's own machine is at an address that says
        // nothing to the others.
        let outside = near.iter().any(|n| !n.1.ip().to_canonical().is_loopback());
        let there = |id: PeerId| self.players.iter().any(|p| p.id == id && !p.loading);
        let will = Will {
            world: estate.world,
            known: estate.known,
            next_peer: estate.next_peer,
            clients: estate.max_clients,
            nearby: self.listed,
            heirs: near
                .iter()
                .filter(|n| !(outside && n.1.ip().to_canonical().is_loopback()) && there(n.0))
                .copied()
                .collect(),
        };
        let mut bytes = vec![WILL];
        if rmp_serde::encode::write(&mut bytes, &will).is_err() {
            return;
        }
        let mut hash = std::hash::DefaultHasher::new();
        hash.write(&bytes);
        let hash = hash.finish();
        for (&peer, &link) in &self.links {
            let to = by_lobby || near.iter().any(|n| n.0 == peer);
            if to
                && self.hosts.told.get(&peer) != Some(&(link, hash))
                && m.send_internal(peer, true, bytes.clone()).is_ok()
            {
                self.hosts.told.insert(peer, (link, hash));
            }
        }
    }

    /// Client: the host said what the next one needs.
    pub(super) fn hear_will(&mut self, said: &[u8]) {
        if let Ok(will) = rmp_serde::from_slice::<Will>(said) {
            self.hosts.will = Some(will);
        }
    }

    /// Client: a list came from the host, with the ids new hosts had. The
    /// first list of a session is no news.
    pub(super) fn hear_hosts(&mut self, swaps: Vec<PeerId>) {
        let known = self.hosts.swaps.len();
        self.hosts.moving = None;
        if self.hosts.heard && swaps.len() <= MAX_SWAPS {
            for &was in swaps.iter().skip(known) {
                self.change_places(was);
            }
        }
        self.hosts.heard = true;
        self.hosts.swaps = swaps;
    }

    /// The player `was` is the host now, and the last host would be `was`.
    fn change_places(&mut self, was: PeerId) {
        for p in &mut self.players {
            p.id = swapped(p.id, was);
            p.is_host = p.id == PeerId::HOST;
        }
        let host = self.players.iter().find(|p| p.is_host);
        self.changes.push(Change::Host(HostChanged {
            was,
            name: host.map(|p| p.name.clone()).unwrap_or_default(),
        }));
    }

    /// Client, every frame: goes on to the next host once this one is gone.
    /// `ready`: this machine has the whole game, so it can host.
    pub(super) fn go_on(&mut self, m: &mut NetMessages, now: f64, ready: bool) {
        let end = m.host_end();
        if self.hosts.moving.is_none() {
            let (Some(end), Some(will)) = (end, &self.hosts.will) else {
                return;
            };
            if end == HostEnd::Refused {
                return;
            }
            let by_lobby = m.moves_host();
            let mut next = VecDeque::new();
            let mut until = now;
            if let Some(at) = m.host_at().filter(|_| end == HostEnd::Silent) {
                next.push_back(Next::At(at, if by_lobby { LOBBY } else { ASK_AGAIN }));
            } else if by_lobby {
                until += LOBBY;
            }
            if !by_lobby {
                // Only from a host next door, and only to somebody there.
                if will.heirs.is_empty() || !m.host_at().is_some_and(is_near) {
                    return;
                }
                let me = self.players.iter().find(|p| p.is_me).map(|p| p.id);
                for &(id, at) in will.heirs.iter().filter(|h| is_near(h.1)) {
                    if Some(id) == me {
                        next.push_back(Next::Me);
                        break;
                    }
                    next.push_back(Next::At(at, ANSWER));
                }
            }
            self.hosts.moving = Some(Moving { next, until });
        }
        let Some(moving) = &mut self.hosts.moving else { return };
        let mut next = match m.next_host() {
            Some(NextHost::Me) => Some(Next::Me),
            Some(NextHost::At(at)) => Some(Next::At(at, LOBBY)),
            None => None,
        };
        // By address, who refuses is not the next host.
        let refused = end.is_some() && !m.moves_host();
        if next.is_none() && !m.is_connected(PeerId::HOST) && (now >= moving.until || refused) {
            next = moving.next.pop_front();
            if next.is_none() {
                self.stay_behind();
                return;
            }
        }
        match next {
            Some(Next::At(at, wait)) => {
                m.follow(at);
                moving.until = now + wait;
            }
            // Who is still on the way into the game has nothing to go on with.
            Some(Next::Me) if ready && m.can_host() => self.hosts.takes_over = true,
            Some(Next::Me) => self.stay_behind(),
            None => {}
        }
    }

    /// Nobody hosts: the game is over here.
    fn stay_behind(&mut self) {
        self.hosts.moving = None;
        self.hosts.will = None;
    }

    /// This client is the server from now on: what its endpoint needs, and
    /// the id this player had.
    pub(crate) fn inherit(&mut self, now: f64) -> Option<(Estate, PeerId)> {
        let was = self.players.iter().find(|p| p.is_me)?.id;
        let mut will = self.hosts.will.take()?;
        for known in &mut will.known {
            known.1 = swapped(known.1, was);
        }
        self.change_places(was);
        self.players.sort_by_key(|p| !p.is_host);
        self.hosts.swaps.push(was);
        let hosts = Hosts {
            swaps: std::mem::take(&mut self.hosts.swaps),
            ..Hosts::default()
        };
        self.hosts = hosts;
        self.world = Some(will.world);
        self.listed = will.nearby;
        self.my_key = will.known.iter().find(|k| k.1 == PeerId::HOST).map(|k| k.0);
        self.keys = will.known.iter().map(|k| (k.1, player_key::to_text(&k.0))).collect();
        self.names = self.players.iter().map(|p| (p.id, p.name.clone())).collect();
        self.links.clear();
        self.waiting.clear();
        self.placed.clear();
        self.told_world.clear();
        self.greeted = None;
        self.dedicated = false;
        self.next_pings = 0.0;
        self.remove(was);
        for p in self.players.iter_mut().filter(|p| !p.is_me) {
            p.loading = true;
            self.hosts.expected.insert(p.id, now + REGROUP);
        }
        let estate = Estate {
            world: will.world,
            known: will.known,
            next_peer: will.next_peer,
            max_clients: will.clients,
        };
        Some((estate, was))
    }

    /// New host: whether `peer` was in the game with the last one and is back
    /// in it.
    pub(super) fn is_back(&mut self, peer: PeerId) -> bool {
        self.hosts.expected.remove(&peer).is_some()
    }

    /// New host: who doesn't come has left.
    pub(super) fn miss(&mut self, now: f64) -> bool {
        let gone: Vec<PeerId> = self
            .hosts
            .expected
            .iter()
            .filter(|&(peer, &until)| now >= until && !self.links.contains_key(peer))
            .map(|(&peer, _)| peer)
            .collect();
        for &peer in &gone {
            self.hosts.expected.remove(&peer);
            self.remove(peer);
        }
        self.hosts.missed.extend(&gone);
        !gone.is_empty()
    }

    /// Tells the game what changed.
    pub(crate) fn tell(&mut self, events: &mut Events) {
        for change in self.changes.drain(..) {
            match change {
                Change::Joined(player, name) => events.send(super::PlayerJoined { player, name }),
                Change::Left(player, name) => events.send(PlayerLeft { player, name }),
                Change::Host(changed) => events.send(changed),
            }
        }
    }
}
