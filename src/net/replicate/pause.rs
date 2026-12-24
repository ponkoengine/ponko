//! While no tick runs: the game is paused, or in very slow motion. The others
//! play on, so what they send is still read and acknowledged. Events wait for
//! the next tick; what the server shows is shown.

use std::collections::BTreeMap;

use ponko_ecs::World;

use super::{Inner, MAX_INBOX, ReplicationRole, Target};
use crate::events::Events;
use crate::net::{NetMessages, PeerId};

/// Seconds without a tick after which the game counts as paused.
const AFTER: f64 = 0.1;
/// Events of one peer that wait for the next tick; past it the oldest go.
const KEPT: usize = 4096;
/// Their bytes.
const KEPT_BYTES: usize = 4 * 1024 * 1024;

/// How long no tick ran, on the endpoint's clock (it goes on in a pause).
#[derive(Default)]
pub(super) struct Pause {
    /// The last tick, or the last look at what arrived since. `None` before
    /// the first tick: the game's rate isn't known yet.
    at: Option<f64>,
    /// A tick ran since the last frame.
    ticked: bool,
    paused: bool,
    /// All seconds without ticks: how far this game's ticks are behind.
    pub(super) missed: f64,
    /// The events that waited when it last looked.
    waiting: usize,
}

impl Pause {
    /// A tick begins.
    pub(super) fn tick(&mut self, now: f64, dt: f64) {
        if std::mem::take(&mut self.paused)
            && let Some(at) = self.at
        {
            self.missed += (now - at - dt).max(0.0);
        }
        self.at = Some(now);
        self.ticked = true;
        self.waiting = 0;
    }

    /// Once a frame: whether it is time to look at what arrived.
    fn is_due(&mut self, now: f64, dt: f64) -> bool {
        let Some(at) = self.at else { return false };
        if std::mem::take(&mut self.ticked) {
            return false;
        }
        if now < at {
            // The clock of another session.
            self.at = Some(now);
            return false;
        }
        let since = now - at;
        let wait = if self.paused { dt } else { AFTER.max(2.0 * dt) };
        if since < wait {
            return false;
        }
        self.missed += if self.paused { since } else { since - dt };
        self.paused = true;
        self.at = Some(now);
        true
    }
}

impl Inner {
    /// Once a frame, before its ticks.
    pub(super) fn go_on_in_a_pause(&mut self, m: &mut NetMessages, world: &mut World, events: &mut Events) {
        let missed = self.pause.missed;
        if !self.pause.is_due(m.clock().as_secs_f64(), 1.0 / self.hz.max(1.0)) {
            return;
        }
        match self.role {
            ReplicationRole::Client => {
                self.local_time += self.pause.missed - missed;
                if let Some(inputs) = &self.inputs {
                    inputs.undraw(world);
                }
                self.client_receive(m, world, events);
                if self.client.joined && !self.held {
                    self.client_send_events(m);
                    // No input: the character here stands still.
                    self.client.send(m, world, None);
                    self.client.sample(world, &self.kinds, self.local_time);
                }
            }
            ReplicationRole::Server => {
                self.server_receive(m);
                self.server_send_states(Some(m), world);
                self.server_send_events(m);
            }
            ReplicationRole::Off => {}
        }
        self.bound_waiting_events();
    }

    /// Keeps what waits for the next tick bounded, however long that takes.
    fn bound_waiting_events(&mut self) {
        if self.inbox.len() == std::mem::replace(&mut self.pause.waiting, self.inbox.len()) {
            return;
        }
        let mut waiting: BTreeMap<PeerId, (usize, usize)> = BTreeMap::new();
        for (_, from, _, bytes) in &self.inbox {
            let (count, size) = waiting.entry(*from).or_default();
            *count += 1;
            *size += bytes.len();
        }
        let most = KEPT_BYTES.min(MAX_INBOX / waiting.len().max(1));
        let too_much = |&(count, size): &(usize, usize)| count > KEPT || size > most;
        if !waiting.values().any(too_much) {
            return;
        }
        self.inbox.retain(|(_, from, _, bytes)| {
            let Some(left) = waiting.get_mut(from).filter(|w| too_much(w)) else {
                return true;
            };
            left.0 -= 1;
            left.1 -= bytes.len();
            false
        });
        self.pause.waiting = self.inbox.len();
    }

    /// Client: the events for the server go.
    pub(super) fn client_send_events(&mut self, m: &mut NetMessages) {
        for (target, index, tick, payload) in std::mem::take(&mut self.outbox) {
            if target == Target::Server {
                super::send_all(m, PeerId::HOST, &super::event_messages(index, tick, &payload));
            }
        }
    }

    /// Server: the events of its game go, its own to itself.
    pub(super) fn server_send_events(&mut self, m: &mut NetMessages) {
        for (target, index, tick, payload) in std::mem::take(&mut self.outbox) {
            match target {
                Target::Server | Target::Client(PeerId::HOST) => {
                    self.inbox.push((index, PeerId::HOST, tick, payload));
                }
                Target::Client(peer) => {
                    if self.server.clients.get(&peer).is_some_and(|c| c.ready) {
                        super::send_all(m, peer, &super::event_messages(index, tick, &payload));
                    }
                }
                Target::Clients => {
                    let messages = super::event_messages(index, tick, &payload);
                    for (&peer, _) in self.server.clients.iter().filter(|(_, c)| c.ready) {
                        super::send_all(m, peer, &messages);
                    }
                }
            }
        }
    }
}
