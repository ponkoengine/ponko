//! What belongs to the whole game and to no thing in it: resources and
//! states the server has and every client follows
//! ([`Replication::resource`](super::Replication::resource),
//! [`Replication::state`](super::Replication::state)).

use ponko_ecs::{Component, Entity, World};

use super::Replicated;
use super::fields::{Fields, Replicate, schema_of, write_words};
use crate::ctx::Ctx;
use crate::reflect::NotSaved;
use crate::state::{State, States};

/// A condition for [`run_if`](crate::game::IntoSystem::run_if): only where
/// the game is decided, on the server, on a host and in a game played alone.
/// Not on a client, and not in the menu after a
/// [`leave`](crate::net::Networking::leave).
///
/// ```
/// use ponko::net::on_server;
/// use ponko::prelude::*;
/// fn spawn_waves(_ctx: &mut Ctx) {}
/// let game = Game::new("t", 1, 1).add(Phase::AfterPhysics, spawn_waves.run_if(on_server));
/// # let _ = game;
/// ```
#[must_use]
pub fn on_server(ctx: &Ctx) -> bool {
    ctx.net.is_server()
}

/// The component that carries a resource, on an entity of its own.
#[derive(Component, Clone, Default)]
#[component(no_reflect)]
pub(crate) struct Carrier<T: Replicate>(T);

impl<T: Replicate> Replicate for Carrier<T> {
    fn fields(&mut self, fields: &mut Fields<'_>) {
        self.0.fields(fields);
    }
}

/// A resource the server has and the clients follow.
pub(crate) trait SharedResource: Send + Sync {
    /// It exists from before setup.
    fn prepare(&mut self, world: &mut World);
    /// Server: the carrier has the resource's value.
    fn send(&mut self, world: &mut World);
    /// Client: the resource has the carrier's value.
    fn follow(&mut self, world: &mut World);
    /// Another game begins: as it was in the first. `followed`: this machine
    /// was a client in the one that is over.
    fn restart(&mut self, world: &mut World, followed: bool);
    /// This client is the server now, and has the last one's value.
    fn take_over(&mut self, world: &mut World);
}

pub(crate) struct ResourceOf<T> {
    /// What the game set it to before its first tick.
    initial: Option<T>,
    carrier: Option<Entity>,
    /// Client: the value last taken from the carrier, as words.
    taken: Vec<u32>,
    words: [Vec<u32>; 2],
    warned: bool,
}

impl<T: Replicate> ResourceOf<T> {
    pub(crate) fn new() -> Self {
        let words = schema_of::<T>().len();
        Self {
            initial: None,
            carrier: None,
            taken: Vec::new(),
            words: [vec![0; words], vec![0; words]],
            warned: false,
        }
    }

    /// The carrier, where it is still one.
    fn carrier(&mut self, world: &mut World) -> Option<Entity> {
        if self.carrier.is_none_or(|e| world.get::<Carrier<T>>(e).is_none()) {
            let mut found = None;
            world
                .query::<(Entity, &Carrier<T>)>()
                .for_each(|(e, _)| found = Some(e));
            self.carrier = found;
        }
        self.carrier
    }
}

impl<T: Replicate> SharedResource for ResourceOf<T> {
    fn prepare(&mut self, world: &mut World) {
        if world.get_resource::<T>().is_none() {
            world.insert_resource(T::default());
        }
    }

    fn send(&mut self, world: &mut World) {
        self.prepare(world);
        let value = world.resource::<T>().clone();
        if self.initial.is_none() {
            self.initial = Some(value.clone());
        }
        let Some(e) = self.carrier(world) else {
            // Before everything else when a budget is tight: it is small.
            let mark = Replicated::new().global().with_priority(16.0);
            self.carrier = Some(world.spawn((Carrier(value), mark, NotSaved)));
            return;
        };
        let [now, sent] = &mut self.words;
        write_words(&value, now);
        // Written only if it differs as it travels, so that a value that
        // stays costs nothing.
        if let Some(carrier) = world.get::<Carrier<T>>(e) {
            write_words(&carrier.0, sent);
        }
        if now != sent
            && let Some(carrier) = world.get_mut::<Carrier<T>>(e)
        {
            carrier.0 = value;
        }
    }

    fn follow(&mut self, world: &mut World) {
        self.prepare(world);
        if self.initial.is_none() {
            self.initial = Some(world.resource::<T>().clone());
        }
        let Some(e) = self.carrier(world) else { return };
        let Some(server) = world.get::<Carrier<T>>(e).map(|c| c.0.clone()) else {
            return;
        };
        let [now, theirs] = &mut self.words;
        write_words(&server, theirs);
        write_words(world.resource::<T>(), now);
        if now == theirs {
            self.taken.clone_from(theirs);
            return;
        }
        if cfg!(debug_assertions) && !self.warned && *now != self.taken && !self.taken.is_empty() {
            self.warned = true;
            ponko_base::say!(
                Warn,
                "this client changed `{}`, which the server decides (Replication::resource): \
                 it has the server's value again. Change it only where `ctx.net.is_server()`.",
                crate::reflect::short_name(std::any::type_name::<T>())
            );
        }
        self.taken.clone_from(theirs);
        world.insert_resource(server);
    }

    fn restart(&mut self, world: &mut World, followed: bool) {
        self.carrier = None;
        let taken = std::mem::take(&mut self.taken);
        // A client only follows. Another value than the server's last one is
        // the next game's: its host has just set it.
        if followed && !taken.is_empty() {
            self.prepare(world);
            let [now, _] = &mut self.words;
            write_words(world.resource::<T>(), now);
            if *now != taken {
                return;
            }
        }
        if let Some(initial) = &self.initial {
            world.insert_resource(initial.clone());
        }
    }

    fn take_over(&mut self, world: &mut World) {
        // The server's own carrier comes with the first tick.
        if let Some(e) = self.carrier(world) {
            world.despawn(e);
        }
        self.carrier = None;
        self.taken.clear();
    }
}

/// A state machine whose lowest state the server decides.
pub(crate) trait SharedState: Send + Sync {
    /// Server: the state as a message, if it is another than last time.
    fn changed(&mut self, world: &World) -> Option<&[u8]>;
    /// Server: the state as a message, for who comes later.
    fn message(&self) -> &[u8];
    /// Client: the server is in this state.
    fn told(&mut self, message: &[u8]);
    /// Client: goes where the server is.
    fn follow(&mut self, world: &mut World);
    /// Another game begins: as it was in the first. `followed`: this machine
    /// was a client in the one that is over.
    fn restart(&mut self, world: &mut World, followed: bool);
    /// This client is the server now.
    fn take_over(&mut self);
}

pub(crate) struct StateOf<S> {
    initial: Option<S>,
    /// The server's.
    server: Option<S>,
    message: Vec<u8>,
}

impl<S> StateOf<S> {
    pub(crate) fn new() -> Self {
        Self {
            initial: None,
            server: None,
            message: Vec::new(),
        }
    }
}

/// The state below everything pushed on top.
fn lowest<S: States>(state: &State<S>) -> &S {
    state.below().first().unwrap_or(state.get())
}

fn machine<S: States>(world: &World) -> &State<S> {
    match world.get_resource::<State<S>>() {
        Some(state) => state,
        None => panic!(
            "Replication::state: the game has no state `{0}`; add `.state({0}::..)` to the Game",
            crate::reflect::short_name(std::any::type_name::<S>())
        ),
    }
}

impl<S: States> SharedState for StateOf<S> {
    fn changed(&mut self, world: &World) -> Option<&[u8]> {
        let now = lowest(machine::<S>(world));
        if self.initial.is_none() {
            self.initial = Some(now.clone());
        }
        if self.server.as_ref() == Some(now) {
            return None;
        }
        self.server = Some(now.clone());
        self.message = rmp_serde::to_vec(now).unwrap_or_default();
        Some(&self.message)
    }

    fn message(&self) -> &[u8] {
        &self.message
    }

    fn told(&mut self, message: &[u8]) {
        if let Ok(state) = rmp_serde::from_slice(message) {
            self.server = Some(state);
        }
    }

    fn follow(&mut self, world: &mut World) {
        let state = machine::<S>(world);
        if self.initial.is_none() {
            self.initial = Some(lowest(state).clone());
        }
        let Some(server) = self.server.as_ref().filter(|s| *s != lowest(state)) else {
            return;
        };
        let server = server.clone();
        world.resource_mut::<State<S>>().set(server);
    }

    fn take_over(&mut self) {
        self.server = None;
    }

    fn restart(&mut self, world: &mut World, followed: bool) {
        // Not where the last server was: the next game's host went there.
        let server = self.server.take().filter(|_| followed);
        self.message.clear();
        let Some(initial) = &self.initial else { return };
        if let Some(state) = world.get_resource_mut::<State<S>>()
            && state.next().is_none()
            && lowest(state) != initial
            && server.is_none_or(|s| s == *lowest(state))
        {
            state.set(initial.clone());
        }
    }
}
