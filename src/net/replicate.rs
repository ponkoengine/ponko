//! Replication you declare: mark component types as replicated, mark
//! entities, and the engine keeps every client's world in step with the
//! server's.
//!
//! The server is the authority. Every tick it sends each client what
//! changed among the entities that client should see ([interest](Interest)),
//! as small differences from what that client already acknowledged (delta
//! compression), within a bandwidth budget per client, most important
//! first. Clients get the entities spawned, updated and despawned for them
//! as [`Replica`]s. A client's own entities can be **predicted**: its input
//! moves them at once, and the server's state corrects them when it
//! disagrees. Reliable **events** go both ways.
//!
//! ```
//! use ponko::net::{Quantize, Replicate, Replicated, Replication};
//! use ponko::prelude::*;
//!
//! #[derive(Component, Replicate, Clone, Default, PartialEq, Debug)]
//! struct Health {
//!     #[replicate(min = 0.0, max = 100.0, step = 0.5)]
//!     points: f32,
//! }
//!
//! let replication = Replication::new().component::<Health>();
//! let world = Game::new("server", 1, 1)
//!     .replication(replication)
//!     .run_headless_with(3, |ctx| {
//!         ctx.world.spawn((Health { points: 80.0 }, Replicated::new()));
//!     });
//! # let _ = world;
//! ```
//!
//! The same declarations must be made on the server and on every client
//! (same types, in the same order): the server checks a hash of them when
//! a client joins and refuses one that differs.
//!
//! Which side a game is: without a message endpoint, or with one that
//! hosts, it is the server (offline, a single-player game runs the same
//! code); with one that joined, it is a client.

use std::any::TypeId;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec3;
use ponko_ecs::{Component, Entity, World};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, ErrorKind};
use crate::events::Events;
use crate::net::{InterestConfig, NetMessages, PeerId, SnapshotConfig, parts::Interest};

mod bits;
mod client;
mod fields;
mod globals;
mod inputs;
mod kinds;
mod level;
#[cfg(any(feature = "physics", feature = "physics3d"))]
mod near;
mod next_host;
mod pace;
mod pause;
mod prefabs;
mod raw;
mod saved;
mod server;
mod smoothing;
pub(crate) mod walk;
#[cfg(test)]
pub(crate) use server::ResendRules;
mod wire;

pub use globals::on_server;
pub use level::{LevelStart, LevelStarted, Shared};
pub use next_host::HostLeft;
pub use smoothing::Corrected;
pub use walk::LevelView;
#[cfg(feature = "physics")]
pub use walk::Mover2D;
#[cfg(feature = "physics3d")]
pub use walk::Mover3D;

pub use fields::{Fields, Quantize, Replicate, ReplicateField, replicated_bits};
pub use kinds::{RawField, RawType};
/// `#[derive(Replicate)]`: see [`Replicate`](trait@Replicate).
pub use ponko_macros::Replicate;

use inputs::{InputStream, Inputs, Predicted};
use kinds::{Kind, Raw};
use raw::{RawInterpolated, RawPredicted, RawValue};

/// Bandwidth a server sends each client at most, by default: 64 KB/s.
pub const DEFAULT_BUDGET: u32 = 64_000;

/// A replicated entity's id: the same on the server and every client.
/// [`Replicated::net_id`] on the server, [`Replica::id`] on clients, and
/// [`Replication::entity`] finds the entity of an id on either side.
///
/// A component can refer to another entity by its `NetId` (a target, an
/// owner); it travels as a number, in components and in events alike.
///
/// ```
/// let id = ponko::net::NetId::from_index(7);
/// assert_eq!(id.index(), 7);
/// assert_eq!(serde_json::to_string(&id).unwrap(), "7");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct NetId(pub(crate) u32);

impl NetId {
    /// The id with this index (ids count up from 0 and are reused once
    /// every client forgot the entity that had one).
    #[must_use]
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    /// The id's index.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

impl ReplicateField for NetId {
    fn replicate_field(&mut self, name: &str, quantize: Quantize, fields: &mut Fields<'_>) {
        fields.u32(name, &mut self.0, quantize);
    }
}

/// Marks an entity for replication (server side). Its replicated
/// components go to every client that should see it, and its despawn
/// (or the marker's removal) despawns it there.
///
/// ```
/// use ponko::net::{PeerId, Replicated};
/// let npc = Replicated::new();
/// assert_eq!(npc.owner(), None);
/// let player = Replicated::owned_by(PeerId::from_bits(3)).with_priority(4.0);
/// assert_eq!(player.owner(), Some(PeerId::from_bits(3)));
/// assert_eq!(player.priority(), 4.0);
/// ```
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Replicated {
    owner: Option<PeerId>,
    /// Whom it was made for: it goes when they do, and comes back to them
    /// from whoever it was handed to.
    made_for: Option<PeerId>,
    made: Made,
    priority: f32,
    global: bool,
    stays: bool,
    id: Option<u32>,
    /// The declared prefab it is, from 1 on; 0: none.
    prefab: u16,
}

/// Which of a player's things was made first. It makes no difference
/// between two marks.
#[derive(Clone, Copy, Debug)]
struct Made(u64);

impl PartialEq for Made {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Made {
    fn now() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        Self(COUNT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for Replicated {
    fn default() -> Self {
        Self::new()
    }
}

impl Replicated {
    /// An entity the server owns.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            owner: None,
            made_for: None,
            made: Made(0),
            priority: 1.0,
            global: false,
            stays: false,
            id: None,
            prefab: 0,
        }
    }

    /// An entity made for `peer`, who owns it: that client's input moves it
    /// ([`Replication::predicted`]), it is sent to that client in every
    /// packet whatever the budget, and the client sees it as
    /// [`Replica::is_mine`]. [`PeerId::HOST`] is the host's own player.
    /// When the player leaves it goes too, unless it [`stays`](Self::stays).
    /// What they were only handed ([`set_owner`](Self::set_owner)) doesn't.
    #[must_use]
    pub fn owned_by(peer: PeerId) -> Self {
        Self {
            owner: Some(peer),
            made_for: Some(peer),
            made: Made::now(),
            ..Self::new()
        }
    }

    /// How much this entity matters when the budget can't send everything:
    /// an entity that waited gains its priority every tick until it is
    /// sent. Default 1; 0 sends it only when nothing else waits.
    #[must_use]
    pub const fn with_priority(mut self, priority: f32) -> Self {
        self.priority = priority;
        self
    }

    /// Sent to every client, whatever [interest](Replication::interest)
    /// says (a scoreboard, the match clock).
    #[must_use]
    pub const fn global(mut self) -> Self {
        self.global = true;
        self
    }

    /// Keeps the entity when the player who owns it leaves (a house, a car
    /// left running). It is theirs again when they come back, also after a
    /// crash or a restart of their game. Their character waits like that too:
    /// it is the first thing made for them ([`owned_by`](Self::owned_by)) after
    /// [`SpawnPlayer`](crate::net::SpawnPlayer), or after the one before it
    /// was despawned. No new `SpawnPlayer` comes while it is there.
    #[must_use]
    pub const fn stays(mut self) -> Self {
        self.stays = true;
        self
    }

    /// Whether it [`stays`](Self::stays) its owner's while they are away.
    #[must_use]
    pub const fn will_stay(&self) -> bool {
        self.stays
    }

    /// [`stays`](Self::stays), or not, for an entity that is there already.
    ///
    /// ```
    /// use ponko::net::{PeerId, Replicated};
    /// use ponko::prelude::*;
    /// /// The boat waits for its captain, also while they are away.
    /// fn take_the_helm(ctx: &mut Ctx, boat: Entity, captain: PeerId) {
    ///     if let Some(mark) = ctx.world.get_mut::<Replicated>(boat) {
    ///         mark.set_owner(Some(captain));
    ///         mark.set_stays(true);
    ///     }
    /// }
    /// # let _ = take_the_helm;
    /// ```
    pub fn set_stays(&mut self, stays: bool) {
        self.stays = stays;
    }

    /// Who owns it.
    #[must_use]
    pub const fn owner(&self) -> Option<PeerId> {
        self.owner
    }

    /// Hands the entity to another owner (or back to the server with
    /// `None`). Clients see a new authority epoch ([`Replica::epoch`]), so
    /// the old owner's predictions are dropped.
    ///
    /// When the new owner leaves, the entity goes back to the player it was
    /// made for ([`owned_by`](Self::owned_by)) if they are in the game, else
    /// to the server: the car, the key or the boat of a level is never lost
    /// with a player. If it [`stays`](Self::stays), it waits for them instead.
    pub fn set_owner(&mut self, owner: Option<PeerId>) {
        self.owner = owner;
    }

    /// Its priority.
    #[must_use]
    pub const fn priority(&self) -> f32 {
        self.priority
    }

    /// Changes its priority.
    pub fn set_priority(&mut self, priority: f32) {
        self.priority = priority;
    }

    /// Whether it ignores interest.
    #[must_use]
    pub const fn is_global(&self) -> bool {
        self.global
    }

    /// Makes it ignore interest (every client gets it), or not.
    ///
    /// ```
    /// let mut r = ponko::net::Replicated::new();
    /// r.set_global(true);
    /// assert!(r.is_global());
    /// ```
    pub fn set_global(&mut self, global: bool) {
        self.global = global;
    }

    /// Its net id, once the server gave it one (at the end of the tick it
    /// was spawned in).
    #[must_use]
    pub fn net_id(&self) -> Option<NetId> {
        self.id.map(NetId)
    }
}

/// A client's copy of a server entity, spawned and despawned by the
/// engine. Its replicated components arrive with it.
///
/// ```
/// use ponko::net::Replica;
/// use ponko::prelude::*;
/// fn count_mine(ctx: &mut Ctx) -> usize {
///     ctx.world.query::<&Replica>().iter().filter(|r| r.is_mine()).count()
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replica {
    id: NetId,
    owner: Option<PeerId>,
    epoch: u16,
    mine: bool,
}

impl Replica {
    /// Its net id.
    #[must_use]
    pub const fn id(&self) -> NetId {
        self.id
    }

    /// Who owns it.
    #[must_use]
    pub const fn owner(&self) -> Option<PeerId> {
        self.owner
    }

    /// The authority epoch: bumped on the server every time the owner
    /// changes ([`Authority`](crate::net::parts::Authority)'s rule).
    #[must_use]
    pub const fn epoch(&self) -> u16 {
        self.epoch
    }

    /// Whether this client owns it.
    #[must_use]
    pub const fn is_mine(&self) -> bool {
        self.mine
    }
}

/// An event that came over the network, in
/// [`ctx.events`](crate::ctx::Ctx::events) as `NetEvent<T>` for every type
/// declared with [`Replication::event`].
///
/// ```
/// use ponko::net::NetEvent;
/// use ponko::prelude::*;
/// struct Chat(String);
/// fn show(ctx: &mut Ctx) {
///     for chat in ctx.events.read::<NetEvent<Chat>>() {
///         println!("{:?} at tick {}: {}", chat.from, chat.tick, chat.event.0);
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct NetEvent<T> {
    /// Who sent it: [`PeerId::HOST`] for the server.
    pub from: PeerId,
    /// From the server: its tick when it sent the event. From a client:
    /// the newest server tick that client had seen (what it was looking
    /// at), for judging what it aimed at.
    pub tick: u64,
    /// The event.
    pub event: T,
}

/// An event declared at run time with [`Replication::raw_event`] (from C or
/// C++): plain bytes, as the sender gave them, read as
/// `NetEvent<RawEvent>` from [`ctx.events`](crate::ctx::Ctx::events). Every
/// raw event type arrives there; [`name`](Self::name) says which one it is.
///
/// ```
/// use ponko::net::{NetEvent, RawEvent};
/// use ponko::prelude::*;
/// fn hits(ctx: &mut Ctx) -> Vec<Vec<u8>> {
///     ctx.events
///         .read::<NetEvent<RawEvent>>()
///         .iter()
///         .filter(|e| e.event.name() == "hit")
///         .map(|e| e.event.bytes.clone())
///         .collect()
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEvent {
    name: Arc<str>,
    kind: u16,
    /// The bytes, exactly as sent.
    pub bytes: Vec<u8>,
}

impl RawEvent {
    /// The name its type was declared with.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The kind its type was declared as: its index among the declared
    /// events ([`Replication::raw_event_kind`]).
    #[must_use]
    pub fn kind(&self) -> u16 {
        self.kind
    }
}

/// The largest event, in bytes (8 MiB): what it takes once it is serialized,
/// or the bytes of a raw one. Send a larger thing in parts.
pub const MAX_EVENT_BYTES: usize = 8 * 1024 * 1024;
/// The largest `EVENT` message: with the longest event type and tick.
const MAX_EVENT_MESSAGE: usize = MAX_EVENT_BYTES + 16;

/// What the server sent one client ([`Replication::peer_stats`]).
///
/// ```
/// assert_eq!(ponko::net::PeerStats::default().bytes_sent, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PeerStats {
    /// State packets sent.
    pub packets_sent: u64,
    /// Their bytes (payload, without the transport's headers).
    pub bytes_sent: u64,
    /// State packets the client acknowledged.
    pub packets_acked: u64,
    /// State packets nobody acknowledged within two seconds (longer on a
    /// link with longer round trips).
    pub packets_lost: u64,
    /// Acknowledgements that came for a packet already counted as lost.
    /// More than a few: the link is much slower than it was.
    pub acks_too_late: u64,
    /// Entity records sent (creates, full states and deltas). A change goes
    /// once; it goes again if it changed again meanwhile, at once if the
    /// client acknowledged later packets but not its one, or if the client
    /// hasn't acknowledged it within the resend timeout (the measured round
    /// trip plus a margin, doubling with each try while nothing is
    /// acknowledged, up to 4 s).
    pub records_sent: u64,
    /// Spawns sent.
    pub creates_sent: u64,
    /// Full states sent (no baseline the client surely still has).
    pub fulls_sent: u64,
    /// Deltas against an acknowledged baseline.
    pub deltas_sent: u64,
    /// Despawns sent (repeated, as records are, until acknowledged).
    pub destroys_sent: u64,
    /// Changed entities left for a later tick by the budget, summed over
    /// ticks.
    pub deferred: u64,
    /// Bytes a second the server sends it at most now: the
    /// [budget](Replication::budget), or less while its connection carries
    /// less.
    pub rate: u32,
}

/// How the server resends to one client ([`Replication::resend_stats`]):
/// what it sent again, and why, and how long it waits now.
///
/// A resend is a record (a spawn, a state or a despawn) that goes again
/// with nothing changed since it last went, because its acknowledgement
/// didn't come. A changed entity's new state is not a resend: it is new.
///
/// ```
/// let s = ponko::net::ResendStats::default();
/// assert_eq!(s.early_resends + s.timeout_resends, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResendStats {
    /// Records sent again at once because the client acknowledged packets
    /// sent after theirs but not theirs (the packet was lost).
    pub early_resends: u64,
    /// Records sent again because the resend timeout passed without an
    /// acknowledgement.
    pub timeout_resends: u64,
    /// Packets called lost (their records went again early) that the
    /// client acknowledged after all: they were only late, and their
    /// resends were needless. Each makes the server tolerate more
    /// reordering ([`reorder_ticks`](Self::reorder_ticks)).
    pub late_acks: u64,
    /// The resend timeout now, in ticks: the smoothed round trip plus four
    /// deviations (at least two ticks, at most a second), doubled for each
    /// [`backoff`](Self::backoff), up to 4 s. Divide by the tick rate for
    /// seconds.
    pub timeout_ticks: u32,
    /// Resend timeouts in a row with nothing acknowledged since (0 while
    /// the client acknowledges); each doubled the timeout.
    pub backoff: u32,
    /// Ticks a packet may arrive behind ones sent after it before the
    /// server calls it lost: the reordering it learned this link has.
    pub reorder_ticks: u32,
}

/// What a client received and predicted ([`Replication::client_stats`]).
///
/// ```
/// assert_eq!(ponko::net::ClientStats::default().corrections, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClientStats {
    /// State packets received.
    pub packets_received: u64,
    /// Their bytes.
    pub bytes_received: u64,
    /// Packets that arrived after a newer one: of those, only records newer
    /// than this client's state of their entity were applied (none, if it
    /// names baselines this client no longer keeps).
    pub packets_stale: u64,
    /// Packets that didn't decode (changed nothing, weren't acknowledged).
    pub packets_bad: u64,
    /// Entity records applied.
    pub records_applied: u64,
    /// Replicas spawned.
    pub spawned: u64,
    /// Replicas despawned.
    pub despawned: u64,
    /// Packets sent to the server (acknowledgements and inputs).
    pub packets_sent: u64,
    /// Their bytes.
    pub bytes_sent: u64,
    /// Predictions the server confirmed.
    pub confirmed: u64,
    /// Predictions the server corrected.
    pub corrections: u64,
    /// Inputs replayed after corrections.
    pub replayed: u64,
}

/// Which side of a replication this game is ([`Replication::role`]).
///
/// ```
/// assert_ne!(ponko::net::ReplicationRole::Server, ponko::net::ReplicationRole::Client);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReplicationRole {
    /// No replication, no tick ran yet, or the player left the game and
    /// hasn't started another ([`ctx.net.leave()`](crate::net::Networking::leave)).
    #[default]
    Off,
    /// The authority: no message endpoint, or one that hosts.
    Server,
    /// Joined a server.
    Client,
}

/// Despawns the entities whose mark `which` picks.
/// Prefabs only join `later`: they have parts, which go with them.
fn despawn_replicated(world: &mut World, later: &mut Vec<Entity>, which: impl Fn(&Replicated) -> bool) {
    let mut gone = Vec::new();
    world
        .query::<(Entity, &Replicated, Option<&crate::scene::PrefabParts>)>()
        .include_disabled()
        .for_each(|(e, r, parts)| {
            if which(r) {
                let whole = r.prefab == 0 && parts.is_none();
                let list = if whole { &mut gone } else { &mut *later };
                list.push(e);
            }
        });
    for e in gone {
        world.despawn(e);
    }
}

/// Whether a `T` can be shown between two values.
fn check_floats<T: Replicate>(call: &str) {
    let n = smoothing::floats_in::<T>();
    assert!(
        n <= smoothing::FLOATS,
        "Replication::{call}: `{}` has {n} floats, and {} is the most",
        crate::reflect::short_name(std::any::type_name::<T>()),
        smoothing::FLOATS
    );
}

pub(crate) type PositionFn = Arc<dyn Fn(&World, Entity) -> Option<Vec3> + Send + Sync>;

/// Whether a player may know of an entity ([`Replication::seen_by`]).
pub(crate) type SeenFn = Arc<dyn Fn(&World, PeerId, Entity) -> bool + Send + Sync>;

/// An event type declared with [`Replication::event`] or
/// [`Replication::raw_event`].
struct EventType {
    name: String,
    delivery: Delivery,
}

/// How an event type's payloads become events.
enum Delivery {
    /// Decoded into a Rust type.
    Typed {
        type_id: TypeId,
        deliver: fn(&mut Events, PeerId, u64, &[u8]) -> bool,
    },
    /// Delivered as they are, as [`RawEvent`]s named this.
    Raw(Arc<str>),
}

impl EventType {
    fn is_type(&self, id: TypeId) -> bool {
        matches!(self.delivery, Delivery::Typed { type_id, .. } if type_id == id)
    }

    fn is_raw(&self, name: &str) -> bool {
        matches!(&self.delivery, Delivery::Raw(n) if &**n == name)
    }
}

/// Where an outgoing event goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Server,
    Client(PeerId),
    Clients,
}

/// Bytes of events that wait at most on a client while it goes to another
/// level. A server that sends more is left.
const MAX_INBOX: usize = 64 * 1024 * 1024;

/// The game's replication: what is replicated (declared once, the same on
/// every side), and the running session: [`ctx.net.replication`](crate::net::Networking::replication).
///
/// Off by default ([`Replication::default`]), and then free: the engine's
/// hooks return at once and nothing travels. [`Replication::new`] starts
/// the declarations; [`Game::replication`](crate::game::Game::replication)
/// gives them to the game.
///
/// ```
/// use ponko::net::{Replicate, Replication};
/// use ponko::prelude::*;
///
/// #[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
/// struct Mover {
///     #[replicate(min = -500.0, max = 500.0, step = 0.01)]
///     position: Vec2,
/// }
///
/// #[derive(Replicate, Clone, Default, PartialEq, Debug)]
/// struct Move {
///     #[replicate(min = -1.0, max = 1.0, step = 0.01)]
///     direction: Vec2,
/// }
///
/// let replication = Replication::new()
///     .input::<Move>()
///     .predicted::<Mover, Move>(|m, input| m.position += input.direction * 0.1)
///     .budget(32_000);
/// assert!(replication.is_active());
/// assert!(!Replication::default().is_active());
/// ```
#[derive(Default)]
pub struct Replication {
    inner: Option<Box<Inner>>,
}

struct Inner {
    kinds: Vec<Kind>,
    stride: usize,
    inputs: Option<Box<dyn InputStream>>,
    events: Vec<EventType>,
    budget: u32,
    /// The fastest client the server takes, in ticks a second (`None`: the
    /// server's rate).
    max_client_hz: Option<f64>,
    interest: Option<InterestConfig>,
    position: PositionFn,
    seen: Option<SeenFn>,
    hash: u64,
    /// The game's time at the last frame, seconds.
    drawn_at: f64,
    role: ReplicationRole,
    /// How long ago interpolated kinds are shown, seconds: the longest.
    past: Option<f64>,
    /// The session ended ([`Replication::end_session`]).
    over: bool,
    /// Server: players who left in this tick.
    leaving: Vec<PeerId>,
    /// Server: who has a character from a save, and whose things wait.
    returning: saved::Returning,
    server: server::Server,
    client: client::Client,
    outbox: Vec<(Target, u16, u64, Vec<u8>)>,
    inbox: Vec<(u16, PeerId, u64, Vec<u8>)>,
    hz: f64,
    tick: u64,
    /// Server: how far it is, for the inputs its clients may send.
    time: inputs::ServerTime,
    /// Client: this game's clock, in seconds of ticks.
    local_time: f64,
    pause: pause::Pause,
    peers: Vec<PeerId>,
    message: Vec<u8>,
    looks: prefabs::Looks,
    /// Server: ticks since the level began.
    level_tick: u32,
    resources: Vec<Box<dyn globals::SharedResource>>,
    /// With the name each is declared by.
    states: Vec<(String, Box<dyn globals::SharedState>)>,
    /// What the player at this machine owns, in the order of the net ids.
    mine: Vec<Entity>,
    /// The level everybody plays.
    level: level::Level,
    level_start: LevelStart,
    /// Prefabs that couldn't be used, named once.
    broken: std::collections::HashSet<String>,
    /// The game says where its entities are ([`Replication::position`]).
    placed: bool,
    host_left: HostLeft,
    /// What a client simulates near its own characters.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    reaches: Vec<near::Reach>,
    /// Client: the host is gone and the next one isn't there yet: all stays
    /// as it was.
    held: bool,
}

impl std::fmt::Debug for Replication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.inner {
            None => f.write_str("Replication(off)"),
            Some(inner) => f
                .debug_struct("Replication")
                .field("role", &inner.role)
                .field("kinds", &inner.kinds.iter().map(|k| &k.name).collect::<Vec<_>>())
                .field("events", &inner.events.iter().map(|e| &e.name).collect::<Vec<_>>())
                .field("budget", &inner.budget)
                .finish_non_exhaustive(),
        }
    }
}

/// Where an entity is, for interest: its 3D transform's position (feature
/// `3d`), else its 2D transform's (on the ground plane z = 0).
fn default_position(world: &World, e: Entity) -> Option<Vec3> {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get::<crate::d3::Transform>(e) {
        return Some(t.position);
    }
    world.get::<crate::d2::Transform>(e).map(|t| t.position.extend(0.0))
}

impl Inner {
    fn new() -> Self {
        Self {
            kinds: Vec::new(),
            stride: 0,
            inputs: None,
            events: Vec::new(),
            budget: DEFAULT_BUDGET,
            max_client_hz: None,
            interest: None,
            position: Arc::new(default_position),
            seen: None,
            hash: 0,
            drawn_at: 0.0,
            role: ReplicationRole::Off,
            past: None,
            over: false,
            leaving: Vec::new(),
            returning: saved::Returning::default(),
            server: server::Server::default(),
            client: client::Client::default(),
            outbox: Vec::new(),
            inbox: Vec::new(),
            hz: 60.0,
            tick: 0,
            time: inputs::ServerTime::default(),
            local_time: 0.0,
            pause: pause::Pause::default(),
            peers: Vec::new(),
            message: Vec::new(),
            looks: prefabs::Looks::default(),
            level_tick: 0,
            resources: Vec::new(),
            states: Vec::new(),
            mine: Vec::new(),
            level: level::Level::default(),
            level_start: LevelStart::WhenAllReady(10.0),
            broken: std::collections::HashSet::new(),
            placed: false,
            host_left: HostLeft::default(),
            #[cfg(any(feature = "physics", feature = "physics3d"))]
            reaches: Vec::new(),
            held: false,
        }
    }

    fn add_kind(&mut self, mut kind: Kind) -> usize {
        if let Some(type_id) = kind.type_id {
            assert!(
                !self.kinds.iter().any(|k| k.type_id == Some(type_id)),
                "Replication: `{}` is declared twice; declare each component once",
                kind.name
            );
        }
        assert!(
            self.kinds.len() < wire::MAX_KINDS,
            "Replication: at most {} component types can be replicated; put fields that change together into one component",
            wire::MAX_KINDS
        );
        kind.offset = self.stride;
        self.stride += kind.words();
        self.kinds.push(kind);
        self.kinds.len() - 1
    }

    fn kind_of<T: 'static>(&self) -> Option<usize> {
        self.kinds.iter().position(|k| k.type_id == Some(TypeId::of::<T>()))
    }

    fn inputs_of<I: Replicate>(&mut self) -> &mut Inputs<I> {
        let name = crate::reflect::short_name(std::any::type_name::<I>());
        let inputs = self.inputs.get_or_insert_with(|| Box::new(Inputs::<I>::new()));
        let found = inputs.name().to_string();
        match inputs.as_any_mut().downcast_mut::<Inputs<I>>() {
            Some(i) => i,
            None => panic!(
                "Replication: the input type is `{found}`, not `{name}`; a game has one input type (put every control in it)"
            ),
        }
    }

    /// The input stream of inputs declared at run time.
    fn raw_inputs(&mut self) -> Option<&mut Inputs<RawValue>> {
        self.inputs.as_mut()?.as_any_mut().downcast_mut::<Inputs<RawValue>>()
    }

    fn raw_inputs_ref(&self) -> Option<&Inputs<RawValue>> {
        self.inputs.as_ref()?.as_any().downcast_ref::<Inputs<RawValue>>()
    }

    /// A hash of everything both sides must declare alike.
    fn schema_hash(&self) -> u64 {
        let mut h = Fnv::new();
        // 2: events in MessagePack (1 sent JSON).
        // 3: `READY` says the client's tick rate.
        // 4: records say which prefab an entity is.
        // 5: packets say which level they are about.
        // 6: resources and states.
        // 7: acknowledgements of up to 1024 packets, large events in pieces.
        // 8: records say what the next host needs of an entity.
        h.str("ponko-replication-8");
        for (name, _) in &self.states {
            h.str("state");
            h.str(name);
        }
        h.u64(self.looks.prefabs.len() as u64);
        for path in &self.looks.prefabs {
            h.str(path);
        }
        for kind in &self.kinds {
            h.str(&kind.name);
            for spec in &kind.specs {
                h.str(&spec.name);
                h.u64(u64::from(spec.bits));
            }
        }
        if let Some(inputs) = &self.inputs {
            h.str(inputs.name());
            if inputs.asks_level() {
                h.str("in level");
            }
            for spec in inputs.specs() {
                h.str(&spec.name);
                h.u64(u64::from(spec.bits));
            }
            h.u64(inputs.predicted());
        }
        for event in &self.events {
            if matches!(event.delivery, Delivery::Raw(_)) {
                // A raw event never matches a typed one of the same name.
                h.str("raw event");
            }
            h.str(&event.name);
        }
        h.0
    }

    fn shown_past(&mut self, delay: f64) {
        self.past = Some(self.past.map_or(delay, |past| past.max(delay)));
    }

    fn switch(&mut self, role: ReplicationRole, world: &mut World) {
        match self.role {
            ReplicationRole::Client => self
                .client
                .reset(world, self.inputs.as_deref_mut(), &mut self.looks.gone),
            // The game that ran here is over: what it shared goes, and only
            // the next server's things come.
            ReplicationRole::Server => despawn_replicated(world, &mut self.looks.gone, |_| true),
            ReplicationRole::Off => {}
        }
        let rules = self.server.rules;
        self.server = server::Server::default();
        self.server.rules = rules;
        self.server.interest = self.interest.clone().map(Interest::new);
        self.client = client::Client::default();
        self.level = level::Level::default();
        if let Some(i) = &mut self.inputs {
            i.reset();
            i.measure_by(self.position.clone());
        }
        self.drawn_at = 0.0;
        // Only a game that was played leaves something behind.
        if self.role != ReplicationRole::Off {
            let followed = self.role == ReplicationRole::Client;
            self.resources.iter_mut().for_each(|r| r.restart(world, followed));
            self.states.iter_mut().for_each(|(_, s)| s.restart(world, followed));
        }
        self.mine.clear();
        self.outbox.clear();
        self.inbox.clear();
        self.leaving.clear();
        self.returning = saved::Returning::default();
        self.hash = self.schema_hash();
        self.role = role;
        self.over = false;
        self.held = false;
    }

    fn deliver(&mut self, events: &mut Events) {
        if let Some(inputs) = &mut self.inputs {
            for (kind, entity, distance) in inputs.corrections().drain(..) {
                let component = self.kinds[kind].name.clone();
                events.send(Corrected {
                    entity,
                    component,
                    distance,
                });
            }
        }
        for (index, from, tick, bytes) in self.inbox.drain(..) {
            match self.events.get(usize::from(index)).map(|t| &t.delivery) {
                Some(Delivery::Typed { deliver, .. }) => {
                    let _ = deliver(events, from, tick, &bytes);
                }
                Some(Delivery::Raw(name)) => events.send(NetEvent {
                    from,
                    tick,
                    event: RawEvent {
                        name: name.clone(),
                        kind: index,
                        bytes,
                    },
                }),
                None => {}
            }
        }
    }

    // Server.

    fn server_begin(&mut self, endpoint: Option<&mut NetMessages>, events: &mut Events) {
        self.time.ticks += 1.0 / self.hz.max(1.0);
        if let Some(m) = endpoint {
            self.server_receive(m);
            self.direct_level(Some(m), events);
        } else {
            self.direct_level(None, events);
        }
        self.deliver(events);
    }

    /// Server: who came and went, and what the clients sent.
    fn server_receive(&mut self, m: &mut NetMessages) {
        self.time.clock = m.clock().as_secs_f64();
        // Who is connected: new peers get a hello, gone ones are forgotten.
        self.peers.clear();
        self.peers.extend(m.peer_ids());
        let gone: Vec<PeerId> = self
            .server
            .clients
            .iter()
            .filter(|&(&p, conn)| m.link_of(p) != Some(conn.link))
            .map(|(&p, _)| p)
            .collect();
        for &peer in &gone {
            self.server.remove_client(peer);
            if let Some(i) = &mut self.inputs {
                i.forget(peer);
            }
        }
        // At the end of the tick, after the game has read `PlayerLeft`.
        self.leaving.extend(gone);
        for i in 0..self.peers.len() {
            let peer = self.peers[i];
            if let Some(link) = m.link_of(peer)
                && !self.server.clients.contains_key(&peer)
            {
                self.server.add_client(peer, link);
                self.message.clear();
                self.message.push(wire::HELLO);
                self.message.extend_from_slice(&self.hash.to_le_bytes());
                self.message.extend_from_slice(&peer.to_bits().to_le_bytes());
                self.message.extend_from_slice(&self.hz.to_le_bytes());
                let _ = m.send_internal(peer, true, self.message.clone());
            }
        }
        while let Some((peer, reliable, bytes)) = m.next_internal() {
            if reliable {
                self.server_message(m, peer, &bytes);
            } else {
                let level = self.level.number;
                let _ = self
                    .server
                    .receive(peer, &bytes, self.stride, self.tick, level, self.inputs.as_deref_mut());
            }
        }
    }

    fn server_message(&mut self, m: &mut NetMessages, peer: PeerId, bytes: &[u8]) {
        let Some((&kind, rest)) = bytes.split_first() else {
            return;
        };
        let Some(conn) = self.server.clients.get_mut(&peer) else {
            return;
        };
        match kind {
            wire::READY => {
                if conn.ready {
                    return;
                }
                let word = |at: usize| rest.get(at..at + 8).and_then(|b| b.try_into().ok());
                let theirs = word(0).map(u64::from_le_bytes);
                let hz = word(8).map_or(f64::NAN, f64::from_le_bytes);
                let most = self.max_client_hz.unwrap_or(self.hz);
                let refused = if theirs != Some(self.hash) {
                    "the server replicates different components, inputs or events (a different build?)".to_string()
                } else if !(1.0..=most).contains(&hz) {
                    format!(
                        "this game runs {hz} ticks a second; the server, at {}, takes clients at 1 to {most} \
                         (Replication::max_client_hz)",
                        self.hz
                    )
                } else {
                    conn.ready = true;
                    conn.hz = hz;
                    if let Some(inputs) = &mut self.inputs {
                        inputs.joined(peer, hz, self.time);
                    }
                    for i in 0..self.states.len() {
                        self.send_state(m, peer, i);
                    }
                    return;
                };
                conn.rejected = true;
                let mut reply = vec![wire::REJECT];
                reply.extend_from_slice(refused.as_bytes());
                let _ = m.send_internal(peer, true, reply.clone());
            }
            wire::IN_LEVEL if conn.ready => self.is_in_level(peer, rest),
            wire::EVENT if conn.ready => {
                if let Some((index, tick, payload)) = read_event(rest) {
                    self.inbox.push((index, peer, tick, payload.to_vec()));
                }
            }
            wire::EVENT_PART | wire::EVENT_END if conn.ready => match join_pieces(&mut conn.pieces, kind, rest) {
                Ok(None) => {}
                Ok(Some(whole)) => self.server_message(m, peer, &whole),
                Err(TooLarge) => _ = m.disconnect(peer),
            },
            _ => {}
        }
    }

    /// Players left: what was made for them goes, what they were handed goes
    /// back.
    fn let_go(&mut self, world: &mut World) {
        let leaving = std::mem::take(&mut self.leaving);
        if leaving.is_empty() {
            return;
        }
        let left = |r: &Replicated| !r.stays && r.owner.is_some_and(|o| leaving.contains(&o));
        despawn_replicated(world, &mut self.looks.gone, |r| left(r) && r.owner == r.made_for);
        let there = |p: &PeerId| *p == PeerId::HOST || self.server.clients.contains_key(p);
        world.query::<&mut Replicated>().include_disabled().for_each(|r| {
            if left(r) && r.owner != r.made_for {
                r.owner = r.made_for.filter(there);
            }
        });
    }

    /// Server: state machine `i` as it is, unless no tick ran yet.
    fn send_state(&mut self, m: &mut NetMessages, peer: PeerId, i: usize) {
        let message = self.states[i].1.message();
        if message.is_empty() {
            return;
        }
        self.message.clear();
        self.message.extend_from_slice(&[wire::GAME_STATE, i as u8]);
        self.message.extend_from_slice(message);
        let _ = m.send_internal(peer, true, self.message.clone());
    }

    fn server_end(&mut self, mut endpoint: Option<&mut NetMessages>, world: &mut World) {
        self.resources.iter_mut().for_each(|r| r.send(world));
        self.server_send_states(endpoint.as_deref_mut(), world);
        self.let_go(world);
        self.server
            .refresh(world, &mut self.looks.arrived, &self.returning.characters);
        self.returning.follow(self.server.found(), world);
        if let Some(inputs) = &mut self.inputs {
            inputs.server_tick(world, self.server.owned(), self.time, self.hz.max(1.0));
        }
        self.level_tick = self.level_tick.wrapping_add(1);
        self.mine.clear();
        let owned = self.server.owned().iter();
        self.mine.extend(owned.filter(|o| o.0 == PeerId::HOST).map(|&(_, e)| e));
        let Some(m) = endpoint else {
            // Offline: only the host's own deliveries.
            self.server.idle();
            self.flush_local();
            return;
        };
        let any_ready = self.server.clients.values().any(|c| c.entered);
        if any_ready {
            self.server.extract(world, &self.kinds, self.stride, &*self.position);
            self.server.look(world, self.seen.as_ref());
        } else {
            self.server.idle();
        }
        self.server_send_events(m);
        if any_ready {
            // A relay takes so much from this host, for all clients together;
            // a part is for events, headers and acknowledgements.
            let clients = self.server.clients.values().filter(|c| c.entered).count();
            let share = m
                .carries()
                .map(|all| (f64::from(all) * 0.85 / clients.max(1) as f64) as u32);
            let settings = server::SendSettings {
                budget: share.map_or(self.budget, |share| share.min(self.budget)),
                hz: self.hz,
                tick: self.tick,
                level: self.level.number,
            };
            self.server
                .send(m, &self.kinds, self.stride, settings, self.inputs.as_deref());
        }
    }

    /// Server: the state machines that changed.
    fn server_send_states(&mut self, mut endpoint: Option<&mut NetMessages>, world: &mut World) {
        for i in 0..self.states.len() {
            if self.states[i].1.changed(world).is_none() {
                continue;
            }
            let Some(m) = endpoint.as_deref_mut() else { continue };
            self.peers.clear();
            let ready = self.server.clients.iter().filter(|(_, c)| c.ready);
            self.peers.extend(ready.map(|(&peer, _)| peer));
            for n in 0..self.peers.len() {
                self.send_state(m, self.peers[n], i);
            }
        }
    }

    fn flush_local(&mut self) {
        for (target, index, tick, payload) in self.outbox.drain(..) {
            if matches!(target, Target::Server | Target::Client(PeerId::HOST)) {
                self.inbox.push((index, PeerId::HOST, tick, payload));
            }
        }
    }

    // Client.

    fn client_begin(&mut self, m: &mut NetMessages, world: &mut World, events: &mut Events) {
        self.client_receive(m, world, events);
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        if !self.reaches.is_empty() && self.inputs.is_some() && !self.held && !self.is_between_levels() {
            let at = self.reaching(world);
            let dt = (1.0 / self.hz.max(1.0)) as f32;
            self.client.reach(world, &self.reaches, &at, dt);
        }
        if !self.is_between_levels() {
            self.deliver(events);
        }
    }

    /// Client: what the server sent, put into the world.
    fn client_receive(&mut self, m: &mut NetMessages, world: &mut World, events: &mut Events) {
        if self.client.joined && !self.held && m.peer_ids().next().is_none() {
            // The server is gone: so are its entities.
            self.client
                .reset(world, self.inputs.as_deref_mut(), &mut self.looks.gone);
        }
        self.follow_world(world);
        while let Some((peer, reliable, bytes)) = m.next_internal() {
            if peer != PeerId::HOST {
                continue;
            }
            if reliable {
                self.client_message(m, world, &bytes, events);
            } else if self.client.joined && !self.is_between_levels() {
                self.client.receive_state(
                    &bytes,
                    &self.kinds,
                    self.stride,
                    world,
                    self.inputs.as_deref_mut(),
                    self.local_time,
                    &mut self.looks,
                );
            }
        }
        if self.client.joined && !self.is_between_levels() {
            self.resources.iter_mut().for_each(|r| r.follow(world));
            self.states.iter_mut().for_each(|(_, s)| s.follow(world));
        }
        self.client.list_mine(&mut self.mine);
    }

    /// Client: where this machine's characters are.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    fn reaching(&self, world: &World) -> smallvec::SmallVec<[Vec3; 4]> {
        self.mine.iter().filter_map(|&e| (self.position)(world, e)).collect()
    }

    /// Puts the replicas back after the game replaced the world.
    fn follow_world(&mut self, world: &mut World) {
        let inputs = self.inputs.as_deref_mut();
        self.client
            .follow_world(&self.kinds, self.stride, world, inputs, &mut self.looks.arrived);
    }

    fn client_message(&mut self, m: &mut NetMessages, world: &mut World, bytes: &[u8], events: &mut Events) {
        let Some((&kind, rest)) = bytes.split_first() else {
            return;
        };
        match kind {
            wire::HELLO if rest.len() >= 24 => {
                let word = |at: usize| u64::from_le_bytes(rest[at..at + 8].try_into().unwrap_or([0; 8]));
                let (hash, me, hz) = (word(0), PeerId::from_bits(word(8)), f64::from_bits(word(16)));
                if self.held {
                    // The next host: its level comes at once, and what is
                    // here stays on the screen until then.
                    self.client.pieces.clear();
                } else if self.client.joined {
                    // A new session on the same endpoint.
                    self.client
                        .reset(world, self.inputs.as_deref_mut(), &mut self.looks.gone);
                }
                self.held = false;
                self.client.me = Some(me);
                self.client.hz = if hz.is_finite() && hz > 0.0 { hz } else { 60.0 };
                self.message.clear();
                self.message.push(wire::READY);
                self.message.extend_from_slice(&self.hash.to_le_bytes());
                self.message.extend_from_slice(&self.hz.to_le_bytes());
                let _ = m.send_internal(PeerId::HOST, true, self.message.clone());
                if hash == self.hash {
                    self.client.joined = true;
                    self.client.error = None;
                } else {
                    self.client.error = Some(
                        "the server replicates different components, inputs or events (a different build?)".into(),
                    );
                }
            }
            wire::GAME_STATE => {
                if let Some((&i, message)) = rest.split_first()
                    && let Some((_, state)) = self.states.get_mut(usize::from(i))
                {
                    state.told(message);
                }
            }
            wire::LEVEL => self.told_level(rest),
            wire::LEVEL_STARTS => self.level_starts(rest, events),
            wire::REJECT => {
                self.client.joined = false;
                self.client.error = Some(String::from_utf8_lossy(rest).into_owned());
            }
            wire::EVENT => {
                if let Some((index, tick, payload)) = read_event(rest) {
                    self.inbox.push((index, PeerId::HOST, tick, payload.to_vec()));
                }
                if self.inbox.iter().map(|e| e.3.len()).sum::<usize>() > MAX_INBOX {
                    self.inbox.clear();
                    let _ = m.disconnect(PeerId::HOST);
                }
            }
            wire::EVENT_PART | wire::EVENT_END => match join_pieces(&mut self.client.pieces, kind, rest) {
                Ok(None) => {}
                Ok(Some(whole)) => self.client_message(m, world, &whole, events),
                Err(TooLarge) => _ = m.disconnect(PeerId::HOST),
            },
            _ => {}
        }
    }

    fn client_end(&mut self, m: &mut NetMessages, world: &mut World) {
        self.follow_world(world);
        if self.held {
            return;
        }
        if !self.client.joined {
            // Events wait for the join, if there can be one.
            if self.client.error.is_some() {
                self.outbox.clear();
            }
            return;
        }
        self.client_send_events(m);
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        if let Some(inputs) = self.inputs.as_deref().filter(|_| !self.reaches.is_empty()) {
            let seq = inputs.next_seq();
            let at = self.reaching(world);
            let time = (self.local_time, (1.0 / self.hz.max(1.0)) as f32);
            let reaches = (&*self.reaches, &*at);
            self.client.touched(world, reaches, &self.kinds, self.stride, seq, time);
        }
        self.client.send(m, world, self.inputs.as_deref_mut());
        self.client.sample(world, &self.kinds, self.local_time);
    }

    fn queue_event<T: Serialize + 'static>(&mut self, target: Target, event: &T) {
        let Some(index) = self.events.iter().position(|e| e.is_type(TypeId::of::<T>())) else {
            panic!(
                "Replication: `{0}` isn't a declared event; add `.event::<{0}>()` to the Replication",
                crate::reflect::short_name(std::any::type_name::<T>())
            );
        };
        match encode_event(event) {
            Ok(payload) => {
                assert!(
                    payload.len() <= MAX_EVENT_BYTES,
                    "Replication: event `{}` takes {} bytes, more than MAX_EVENT_BYTES ({MAX_EVENT_BYTES}); send it in parts",
                    self.events[index].name,
                    payload.len()
                );
                self.queue_payload(target, index, payload);
            }
            Err(e) => panic!(
                "Replication: event `{}` doesn't serialize: {e}",
                std::any::type_name::<T>()
            ),
        }
    }

    fn queue_raw(&mut self, target: Target, name: &str, bytes: &[u8]) -> Result<(), Error> {
        let Some(index) = self.events.iter().position(|e| e.is_raw(name)) else {
            return Err(undeclared_raw(name));
        };
        if bytes.len() > MAX_EVENT_BYTES {
            return Err(Error::new(
                ErrorKind::Limit,
                format!(
                    "Replication: raw event `{name}` has {} bytes, more than {MAX_EVENT_BYTES}",
                    bytes.len()
                ),
            ));
        }
        self.queue_payload(target, index, bytes.to_vec());
        Ok(())
    }

    /// Whether `name` is a declared raw event.
    fn check_raw(&self, name: &str) -> Result<(), Error> {
        match self.events.iter().any(|e| e.is_raw(name)) {
            true => Ok(()),
            false => Err(undeclared_raw(name)),
        }
    }

    fn queue_payload(&mut self, target: Target, index: usize, payload: Vec<u8>) {
        let tick = match self.role {
            ReplicationRole::Client => self.client.server_tick,
            _ => self.tick,
        };
        self.outbox.push((target, index as u16, tick, payload));
    }
}

fn undeclared_raw(name: &str) -> Error {
    Error::new(
        ErrorKind::NotFound,
        format!("Replication: `{name}` isn't a declared raw event; add `.raw_event(\"{name}\")` to the Replication"),
    )
}

impl Inner {
    fn declare_event(&mut self, name: String, delivery: Delivery) {
        assert!(
            self.events.len() < usize::from(u16::MAX),
            "Replication: at most {} event types can be declared; put related events into one enum",
            u16::MAX
        );
        self.events.push(EventType { name, delivery });
    }
}

/// An event's payload: MessagePack, with fields by position (no names),
/// so a small event takes a few bytes.
fn encode_event<T: Serialize>(event: &T) -> Result<Vec<u8>, rmp_serde::encode::Error> {
    rmp_serde::to_vec(event)
}

/// An `EVENT` message: the kind, the event type and the tick as varints,
/// then the payload. A large one is cut into pieces, which are sent in order.
fn event_messages(index: u16, tick: u64, payload: &[u8]) -> Vec<renet::Bytes> {
    let mut whole = Vec::with_capacity(payload.len() + 16);
    whole.push(wire::EVENT);
    push_varint(&mut whole, u64::from(index));
    push_varint(&mut whole, tick);
    whole.extend_from_slice(payload);
    if whole.len() <= wire::PIECE {
        return vec![whole.into()];
    }
    let pieces = whole.chunks(wire::PIECE);
    let last = pieces.len() - 1;
    pieces
        .enumerate()
        .map(|(i, piece)| {
            let kind = if i == last { wire::EVENT_END } else { wire::EVENT_PART };
            [&[kind], piece].concat().into()
        })
        .collect()
}

fn send_all(m: &mut NetMessages, peer: PeerId, messages: &[renet::Bytes]) {
    for message in messages {
        // Fails only for a peer that just left.
        let _ = m.send_internal(peer, true, message.clone());
    }
}

/// The other side sends an event no honest one would.
struct TooLarge;

/// One more piece of an event; the whole `EVENT` message with the last one.
fn join_pieces(pieces: &mut Vec<u8>, kind: u8, piece: &[u8]) -> Result<Option<Vec<u8>>, TooLarge> {
    if pieces.len() + piece.len() > MAX_EVENT_MESSAGE {
        // Gives the memory back, which `clear` would keep.
        *pieces = Vec::default();
        return Err(TooLarge);
    }
    pieces.extend_from_slice(piece);
    if kind != wire::EVENT_END {
        return Ok(None);
    }
    let whole = std::mem::take(pieces);
    // Pieces of pieces would never end.
    Ok((whole.first() == Some(&wire::EVENT)).then_some(whole))
}

fn read_event(bytes: &[u8]) -> Option<(u16, u64, &[u8])> {
    let (index, bytes) = take_varint(bytes)?;
    let (tick, bytes) = take_varint(bytes)?;
    Some((u16::try_from(index).ok()?, tick, bytes))
}

/// LEB128: seven bits a byte, low first; the top bit says more follow.
fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn take_varint(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (i, &b) in bytes.iter().enumerate().take(10) {
        value |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value, &bytes[i + 1..]));
        }
    }
    None
}

fn deliver_event<T: DeserializeOwned + Send + Sync + 'static>(
    events: &mut Events,
    from: PeerId,
    tick: u64,
    bytes: &[u8],
) -> bool {
    match rmp_serde::from_slice::<T>(bytes) {
        Ok(event) => {
            events.send(NetEvent { from, tick, event });
            true
        }
        Err(_) => false,
    }
}

/// FNV-1a, for the schema hash: stable across builds and platforms.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.byte(b);
        }
    }
    fn str(&mut self, s: &str) {
        self.u64(s.len() as u64);
        for b in s.bytes() {
            self.byte(b);
        }
    }
}

impl Replication {
    /// An empty declaration: add components, inputs and events to it.
    /// ```
    /// assert!(ponko::net::Replication::new().is_active());
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Some(Box::new(Inner::new())),
        }
    }

    fn declare(&mut self) -> &mut Inner {
        self.inner.get_or_insert_with(|| Box::new(Inner::new()))
    }

    /// Replicates component `T`: clients get its value whenever it
    /// changes, set at once when it arrives.
    ///
    /// # Panics
    /// If `T` was declared already, or past 64 component types.
    ///
    /// ```
    /// use ponko::net::{Replicate, Replication};
    /// use ponko::prelude::*;
    /// #[derive(Component, Replicate, Clone, Default)]
    /// struct Score(#[replicate(bits = 16)] u32);
    /// let r = Replication::new().component::<Score>();
    /// # let _ = r;
    /// ```
    #[must_use]
    pub fn component<T: Replicate + Component>(mut self) -> Self {
        self.declare().add_kind(kinds::typed_kind::<T>());
        self
    }

    /// Replicates component `T`, shown on clients between the values
    /// received, 0.1 s in the past: smooth movement from a few packets per
    /// second. Past the newest value it holds still (nothing more arrives
    /// for an entity that stopped, so it mustn't drift on). Every float of it
    /// moves smoothly, angles and rotations the short way round; whole
    /// numbers and flags change when their time has come. A client's own
    /// entities aren't delayed.
    ///
    /// # Panics
    /// As [`component`](Self::component).
    ///
    /// ```
    /// use ponko::net::{Replicate, Replication};
    /// use ponko::prelude::*;
    /// let r = Replication::new().interpolated::<ponko::d2::Transform>();
    /// # let _ = r;
    /// ```
    #[must_use]
    pub fn interpolated<T: Replicate + Component + Copy>(self) -> Self {
        self.interpolated_with::<T>(SnapshotConfig::default().with_max_extrapolation(0.0))
    }

    /// [`interpolated`](Self::interpolated) with your own delay, buffer
    /// size and extrapolation limit. Predicting past the newest value hides
    /// late packets, but an entity that stops is then shown up to the
    /// limit's worth of movement past where it stopped, until it changes
    /// again.
    ///
    /// # Panics
    /// As [`component`](Self::component), and if `config` isn't valid
    /// ([`SnapshotConfig::validate`]).
    #[must_use]
    pub fn interpolated_with<T: Replicate + Component + Copy>(mut self, config: SnapshotConfig) -> Self {
        if let Err(e) = config.validate() {
            panic!("Replication::interpolated_with: {e}");
        }
        check_floats::<T>("interpolated");
        self.declare().shown_past(config.delay);
        self.declare().add_kind(kinds::interpolated_kind::<T>(config));
        self
    }

    /// The game's input type: what a client sends the server every tick
    /// (set it with [`set_input`](Self::set_input)). The server applies each
    /// input once, in order, to the entities that client owns, through the
    /// steps of [`predicted`](Self::predicted) components; systems read the
    /// last one with [`input_of`](Self::input_of).
    ///
    /// # Panics
    /// If another input type was declared already (a game has one).
    #[must_use]
    pub fn input<I: Replicate>(mut self) -> Self {
        self.declare().inputs_of::<I>();
        self
    }

    /// Replicates component `S`, predicted on the client that owns the
    /// entity: `step` applies an input to it, on that client at once and on
    /// the server when the input arrives. When the server's state differs
    /// from what the client predicted for the same input, the client takes
    /// the server's and replays its newer inputs. Other clients see `S` as a
    /// plain component.
    ///
    /// Both sides round the state to its quantization after every step, so
    /// a step that depends only on the state and the input predicts exactly.
    /// Write the whole movement in `step`: changes other systems make on the
    /// server arrive as corrections. If it meets walls, use
    /// [`predicted_in_level`](Self::predicted_in_level).
    ///
    /// # Panics
    /// As [`component`](Self::component) and [`input`](Self::input).
    #[must_use]
    pub fn predicted<S, I>(mut self, step: impl Fn(&mut S, &I) + Send + Sync + 'static) -> Self
    where
        S: Replicate + Component + PartialEq,
        I: Replicate,
    {
        let inner = self.declare();
        let kind = match inner.kind_of::<S>() {
            Some(k) => k,
            None => inner.add_kind(kinds::typed_kind::<S>()),
        };
        let step: inputs::Step<S, I> = Arc::new(move |s, i, _| step(s, i));
        inner.inputs_of::<I>().steps.push(Box::new(Predicted::new(kind, step)));
        self
    }

    /// [`predicted`](Self::predicted) with a step that also gets the
    /// [`LevelView`]: walls, slopes and moving platforms, each where it was when
    /// the input was given. No game code for collisions, and nothing to
    /// correct as long as the character only meets the level.
    ///
    /// ```
    /// use ponko::net::{Mover2D, Replicate, Replication};
    /// use ponko::prelude::*;
    /// use ponko::d2;
    ///
    /// #[derive(Replicate, Clone, Copy, Default)]
    /// struct Pad {
    ///     #[replicate(bits = 2)]
    ///     run: i8,
    ///     jump: bool,
    /// }
    ///
    /// let r = Replication::new().predicted_in_level::<Mover2D, Pad>(|hero, pad, level| {
    ///     hero.velocity.x = f32::from(pad.run) * 120.0;
    ///     if pad.jump {
    ///         hero.jump(320.0);
    ///     }
    ///     level.move_2d(hero, &d2::Collider::rect(vec2(12.0, 20.0)), &d2::Character::default());
    /// });
    /// # let _ = Game::new("t", 1, 1).physics(vec2(0.0, 980.0)).replication(r);
    /// ```
    ///
    /// The level is what the game's physics has: add
    /// [`Game::physics`](crate::game::Game::physics) or
    /// [`Game::physics3d`](crate::game::Game::physics3d), with the same
    /// gravity on both sides, and load the same level.
    ///
    /// # Panics
    /// As [`component`](Self::component) and [`input`](Self::input).
    #[must_use]
    pub fn predicted_in_level<S, I>(mut self, step: impl Fn(&mut S, &I, &LevelView<'_>) + Send + Sync + 'static) -> Self
    where
        S: Replicate + Component + PartialEq,
        I: Replicate,
    {
        let inner = self.declare();
        let kind = match inner.kind_of::<S>() {
            Some(k) => k,
            None => inner.add_kind(kinds::typed_kind::<S>()),
        };
        let inputs = inner.inputs_of::<I>();
        inputs.steps.push(Box::new(Predicted::new(kind, Arc::new(step))));
        inputs.ask_level();
        self
    }

    /// Shows a [`predicted`](Self::predicted) component smoothly: when the
    /// server puts it elsewhere than predicted (a push, another player in the
    /// way), it is drawn on its way there for about `seconds`, and drawn
    /// between its ticks at any frame rate. The simulation has the right
    /// value at once. Beyond `farthest`, in the unit of your positions
    /// ([`position`](Self::position)), it jumps: a teleport should look like
    /// one.
    ///
    /// Simulation systems read the simulated value, and what runs once a
    /// frame ([`Game::system`](crate::game::Game::system)) the drawn one.
    /// [`Corrected`] tells of each correction.
    ///
    /// ```
    /// use ponko::net::{Replicate, Replication};
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
    /// struct Runner(Vec2);
    /// #[derive(Replicate, Clone, Copy, Default)]
    /// struct Stick(Vec2);
    ///
    /// let replication = Replication::new()
    ///     .predicted::<Runner, Stick>(|runner, stick| runner.0 += stick.0 * 3.0)
    ///     .smooth_corrections::<Runner>(0.1, 80.0);
    /// # let _ = replication;
    /// ```
    ///
    /// # Panics
    /// Unless `S` was declared with `predicted` before, or if it has more
    /// than 32 floats.
    #[must_use]
    pub fn smooth_corrections<S: Replicate + Component>(mut self, seconds: f32, farthest: f32) -> Self {
        check_floats::<S>("smooth_corrections");
        let inner = self.declare();
        let fade = smoothing::Fade { seconds, farthest };
        let known = inner.kind_of::<S>().is_some_and(|kind| match &mut inner.inputs {
            Some(inputs) => inputs.smooth(kind, fade),
            None => false,
        });
        assert!(
            known,
            "Replication::smooth_corrections: declare `.predicted::<{}, _>(..)` before it",
            crate::reflect::short_name(std::any::type_name::<S>())
        );
        self
    }

    /// What a player pushes and throws: a `T` within `radius` of a character
    /// this machine owns moves here at once, with this machine's physics, and
    /// is pulled to where the server has it, however late its news come. When
    /// the player is done with it the server's version shows again.
    ///
    /// `radius` is in the unit of your positions, from middle to middle. The
    /// thing needs its transform replicated
    /// (`.interpolated::<d3::Transform>()`) and a body with a collider on every
    /// machine, the character a kinematic body, which one system moves along
    /// with the predicted character on every machine. The game has an
    /// [`input`](Self::input).
    ///
    /// What your systems change of such a thing on a client stays for as long
    /// as the server takes to answer: run what the hands do (let go, throw) on
    /// the server for everybody and on each machine for
    /// [its own](crate::net::Networking::is_mine) character, and the thing
    /// leaves the hand in the tick of the button.
    ///
    /// ```
    /// use ponko::d3;
    /// use ponko::net::{Replicate, Replication};
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component, Replicate, Clone, Copy, Default)]
    /// struct Barrel;
    /// #[derive(Replicate, Clone, Copy, Default)]
    /// struct Pad { walk: Vec2 }
    ///
    /// let replication = Replication::new()
    ///     .input::<Pad>()
    ///     .component::<Barrel>()
    ///     .interpolated::<d3::Transform>()
    ///     .on_spawn::<Barrel>(|ctx, e| {
    ///         ctx.world.insert(e, d3::RigidBody::dynamic());
    ///         ctx.world.insert(e, d3::Collider::capsule(0.9, 0.4));
    ///     })
    ///     .predicted_near::<Barrel>(1.5);
    /// # let _ = replication;
    /// ```
    ///
    /// # Panics
    /// If `radius` isn't above 0.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    #[must_use]
    pub fn predicted_near<T: Component>(mut self, radius: f32) -> Self {
        assert!(
            radius > 0.0 && radius.is_finite(),
            "Replication::predicted_near: a radius of {radius} reaches nothing; give one above 0"
        );
        self.declare().reaches.push(near::Reach::of::<T>(radius));
        self
    }

    /// Shares resource `T`: the round, the time left, the money everyone
    /// has. The server's systems write `ctx.world.resource_mut::<T>()`, and
    /// everyone reads `ctx.world.resource::<T>()`. It is there from before
    /// setup, `T::default()` until the game or the server says otherwise,
    /// and what a client writes to it doesn't last. A game started after
    /// this one begins with the value of the first.
    ///
    /// `T` derives [`Replicate`], as a component does.
    ///
    /// ```
    /// use ponko::net::{Replicate, Replication, on_server};
    /// use ponko::prelude::*;
    ///
    /// #[derive(Replicate, Clone, Copy, Default)]
    /// struct Round {
    ///     number: u16,
    ///     #[replicate(min = 0.0, max = 600.0, step = 0.1)]
    ///     seconds_left: f32,
    /// }
    ///
    /// fn count_down(ctx: &mut Ctx) {
    ///     let dt = ctx.time.dt();
    ///     ctx.world.resource_mut::<Round>().seconds_left -= dt;
    /// }
    ///
    /// Game::new("Rounds", 1280, 720)
    ///     .replication(Replication::new().resource::<Round>())
    ///     .add(Phase::AfterPhysics, count_down.run_if(on_server))
    ///     .run_headless(3);
    /// ```
    ///
    /// # Panics
    /// If `T` was declared already, or with more than 64 components and
    /// resources.
    #[must_use]
    pub fn resource<T: Replicate>(mut self) -> Self {
        let name = crate::reflect::short_name(std::any::type_name::<T>()).to_string();
        let inner = self.declare();
        assert!(
            inner.kind_of::<globals::Carrier<T>>().is_none(),
            "Replication: resource `{name}` is declared twice; declare each resource once"
        );
        let mut kind = kinds::typed_kind::<globals::Carrier<T>>();
        kind.name = name;
        inner.add_kind(kind);
        inner.resources.push(Box::new(globals::ResourceOf::<T>::new()));
        self
    }

    /// Shares state machine `S` of [`Game::state`](crate::game::Game::state):
    /// when the server goes from the lobby into the game, or to "game over",
    /// so does everyone, and who joins then comes in there. Enter and exit
    /// systems run on every side.
    ///
    /// Only the server's `ctx.set_state` counts. What someone pushes on top
    /// with `ctx.push_state` (a pause menu, a map) is their own. After
    /// [`leave`](crate::net::Networking::leave) it is the first state again.
    ///
    /// ```
    /// use ponko::net::Replication;
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    /// enum Screen { Lobby, Playing, Over }
    ///
    /// Game::new("Rounds", 1280, 720)
    ///     .state(Screen::Lobby)
    ///     .replication(Replication::new().state::<Screen>())
    ///     .run_headless(3);
    /// ```
    ///
    /// # Panics
    /// If `S` was declared already. At the first tick, if the game has no
    /// such state.
    #[must_use]
    pub fn state<S: crate::state::States>(mut self) -> Self {
        let name = crate::reflect::short_name(std::any::type_name::<S>()).to_string();
        let inner = self.declare();
        assert!(
            !inner.states.iter().any(|(n, _)| *n == name) && inner.states.len() < 256,
            "Replication: state `{name}` is declared twice; declare each state once"
        );
        inner.states.push((name, Box::new(globals::StateOf::<S>::new())));
        self
    }

    /// Declares event type `T`, sent with [`to_server`](Self::to_server),
    /// [`to_client`](Self::to_client) and [`to_clients`](Self::to_clients)
    /// and read as [`NetEvent<T>`] from [`ctx.events`](crate::ctx::Ctx::events).
    /// Events are reliable and ordered, delivered at the start of a tick.
    ///
    /// They travel in binary: MessagePack with fields by position (not by
    /// name), so a small event takes a few bytes. A field the type leaves
    /// out when serializing (`#[serde(skip_serializing_if = ...)]`) shifts
    /// the others, and the receiver drops the event: send it as it is.
    ///
    /// # Panics
    /// If `T` was declared already.
    #[must_use]
    pub fn event<T: Serialize + DeserializeOwned + Send + Sync + 'static>(mut self) -> Self {
        let inner = self.declare();
        let name = crate::reflect::short_name(std::any::type_name::<T>()).to_string();
        assert!(
            !inner.events.iter().any(|e| e.is_type(TypeId::of::<T>())),
            "Replication: event `{name}` is declared twice; declare each event once"
        );
        inner.declare_event(
            name,
            Delivery::Typed {
                type_id: TypeId::of::<T>(),
                deliver: deliver_event::<T>,
            },
        );
        self
    }

    /// Declares an event type by name, whose events are plain bytes (for
    /// C and C++, or any game that encodes its own): sent with
    /// [`to_server_raw`](Self::to_server_raw),
    /// [`to_client_raw`](Self::to_client_raw) and
    /// [`to_clients_raw`](Self::to_clients_raw), read as
    /// `NetEvent<`[`RawEvent`]`>` from [`ctx.events`](crate::ctx::Ctx::events).
    /// Reliable and ordered like [typed events](Self::event) (in one order
    /// with them), delivered at the start of a tick, the bytes unchanged.
    ///
    /// Both sides declare it, in the same place among the events: a raw
    /// event never matches a typed one, even of the same name.
    ///
    /// # Panics
    /// If a raw event of this name was declared already.
    ///
    /// ```
    /// use ponko::net::{NetEvent, RawEvent, Replication};
    /// use ponko::prelude::*;
    ///
    /// let world = Game::new("server", 1, 1)
    ///     .replication(Replication::new().raw_event("ping"))
    ///     .run_headless_with(3, |ctx| {
    ///         // Offline, the server is its own client: it hears itself.
    ///         ctx.net.replication.to_server_raw("ping", &[1, 2, 3]).unwrap();
    ///         assert!(ctx.net.replication.to_server_raw("pong", &[]).is_err());
    ///     });
    /// # let _ = world;
    /// ```
    #[must_use]
    pub fn raw_event(mut self, name: &str) -> Self {
        let inner = self.declare();
        assert!(
            !inner.events.iter().any(|e| e.is_raw(name)),
            "Replication: raw event `{name}` is declared twice; declare each event once"
        );
        inner.declare_event(name.to_string(), Delivery::Raw(Arc::from(name)));
        self
    }

    /// Bytes per second the server sends each client at most (default
    /// [`DEFAULT_BUDGET`]). When changes don't fit, the most important wait:
    /// each waiting entity gains its [priority](Replicated::with_priority)
    /// (scaled by its interest ring) every tick, and the highest go first.
    /// A client's own entities are always sent.
    ///
    /// A client whose connection carries less gets less: the server notices
    /// when packets begin to queue on their way, and sends what the
    /// connection takes, the newest state first, so that a slow player sees
    /// fewer updates instead of old ones. A host behind a lobby server's relay
    /// shares what that forwards between its clients. [`PeerStats::rate`] is what each
    /// gets now.
    #[must_use]
    pub fn budget(mut self, bytes_per_second: u32) -> Self {
        self.declare().budget = bytes_per_second;
        self
    }

    /// The fastest client the server takes, in ticks a second
    /// ([`Game::fixed_hz`](crate::game::Game::fixed_hz)). A client may run
    /// at another rate than the server: it says its own when it joins, and
    /// the server applies that many of its inputs a second, and no more. One
    /// that runs faster than this is refused with an
    /// [`error`](Self::error) that names both rates.
    ///
    /// The default follows the tick rate of the server's game. A predicted
    /// step moves by one input, so a client with more ticks moves further:
    /// set it only for a server that runs slower than its clients, to the
    /// clients' rate.
    ///
    /// # Panics
    /// If `hz` isn't a number of at least 1.
    ///
    /// ```
    /// // A 20 Hz server for a game that runs at 30.
    /// let replication = ponko::net::Replication::new().max_client_hz(30.0);
    /// ```
    #[must_use]
    pub fn max_client_hz(mut self, hz: f64) -> Self {
        assert!(
            hz.is_finite() && hz >= 1.0,
            "Replication::max_client_hz: {hz} isn't a tick rate; give a number of at least 1"
        );
        self.declare().max_client_hz = Some(hz);
        self
    }

    /// Sends each client only the entities near it, nearer ones more often
    /// (rings and rates from `config`; see [`Interest`]). A client's
    /// position is its owned entities' (or what
    /// [`set_viewer`](Self::set_viewer) gave), and while it owns nothing
    /// (its character died) where it was last. Entities without a position
    /// and [global](Replicated::global) ones go to everyone.
    ///
    /// # Panics
    /// If `config` isn't valid ([`InterestConfig::validate`]).
    #[must_use]
    pub fn interest(mut self, config: InterestConfig) -> Self {
        if let Err(e) = config.validate() {
            panic!("Replication::interest: {e}");
        }
        self.declare().interest = Some(config);
        self
    }

    /// Where an entity is, for interest. By default its `d3::Transform`
    /// (feature `3d`) or `d2::Transform` position.
    #[must_use]
    pub fn position(mut self, position: impl Fn(&World, Entity) -> Option<Vec3> + Send + Sync + 'static) -> Self {
        self.declare().position = Arc::new(position);
        self.declare().placed = true;
        self
    }

    /// Sends a client only the entities `seen` says its player may know of:
    /// the server asks every tick, for each client and entity. What a player
    /// may no longer know of is despawned on their machine and comes back in
    /// full, so nothing there gives away what hides in the dark. A client's
    /// own entities always go to it, and what is in the level's file is on
    /// every machine anyway.
    ///
    /// ```
    /// use ponko::fog::{FogOfWar, Team};
    /// use ponko::net::{PeerId, Replication};
    /// use ponko::prelude::*;
    /// fn team_of(player: PeerId) -> Team {
    ///     Team(u8::from(player != PeerId::HOST)) // the host against the rest
    /// }
    /// let net = Replication::new().component::<d2::Transform>().seen_by(|world, player, e| {
    ///     let (fog, at) = (world.resource::<FogOfWar>(), world.get::<d2::Transform>(e));
    ///     at.is_none_or(|t| fog.visible(team_of(player), t.position))
    /// });
    /// # let _ = net;
    /// ```
    #[must_use]
    pub fn seen_by(mut self, seen: impl Fn(&World, PeerId, Entity) -> bool + Send + Sync + 'static) -> Self {
        self.declare().seen = Some(Arc::new(seen));
        self
    }

    /// Replicates a component registered at run time (from C or C++): plain
    /// bytes of `size`, whose `fields` say where each replicated value is and
    /// how it travels.
    ///
    /// # Panics
    /// If a field lies outside `size` bytes, its quantization doesn't fit
    /// its type, or past 64 component types.
    #[must_use]
    pub fn raw_component(mut self, name: &str, id: ponko_ecs::ComponentId, size: usize, fields: Vec<RawField>) -> Self {
        for f in &fields {
            assert!(
                f.offset + f.ty.size() <= size,
                "Replication::raw_component: field `{}` of `{name}` lies outside its {size} bytes",
                f.name
            );
        }
        let raw = Raw { id, size, fields };
        let specs = raw.schema();
        self.declare().add_kind(Kind {
            name: name.to_string(),
            specs,
            offset: 0,
            type_id: None,
            access: Box::new(raw.clone()),
            raw: Some(Arc::new(raw)),
        });
        self
    }

    /// The game's input declared at run time (from C or C++), instead of a
    /// Rust type ([`input`](Self::input)): plain bytes of `size` whose
    /// `fields` travel. Set it with [`set_raw_input`](Self::set_raw_input),
    /// read it with [`raw_input_of`](Self::raw_input_of); a tick without
    /// one sends zeroed bytes.
    ///
    /// # Panics
    /// If an input was declared already, or a field lies outside `size`.
    ///
    /// ```
    /// use ponko::net::{Quantize, RawField, RawType, Replication};
    /// let fields = vec![RawField::new("dx", 0, RawType::F32, Quantize::range(-1.0, 1.0, 0.01))];
    /// let r = Replication::new().raw_input("Move", 4, fields);
    /// # let _ = r;
    /// ```
    #[must_use]
    pub fn raw_input(mut self, name: &str, size: usize, fields: Vec<RawField>) -> Self {
        raw::check_fields("raw_input", name, size, &fields);
        let inner = self.declare();
        assert!(
            inner.inputs.is_none(),
            "Replication::raw_input: an input type is declared already; a game has one input type (put every control in it)"
        );
        let proto = RawValue::zeroed(fields.into(), size);
        inner.inputs = Some(Box::new(Inputs::with_proto(name.to_string(), proto)));
        self
    }

    /// Predicts the component declared at run time as `component`
    /// ([`raw_component`](Self::raw_component)) on the client that owns
    /// the entity, as [`predicted`](Self::predicted) does for Rust types:
    /// `step` changes the component's bytes for one input's bytes
    /// ([`raw_input`](Self::raw_input)).
    ///
    /// # Panics
    /// If no component was declared under that name with `raw_component`,
    /// or no input with `raw_input`.
    #[must_use]
    pub fn raw_predicted(mut self, component: &str, step: impl Fn(&mut [u8], &[u8]) + Send + Sync + 'static) -> Self {
        let inner = self.declare();
        let Some((kind, raw)) = inner
            .kinds
            .iter()
            .enumerate()
            .find_map(|(i, k)| (k.name == component).then(|| k.raw.clone().map(|r| (i, r)))?)
        else {
            panic!("Replication::raw_predicted: no component `{component}` was declared with raw_component");
        };
        let Some(inputs) = inner.raw_inputs() else {
            panic!("Replication::raw_predicted: declare the input with raw_input first");
        };
        inputs
            .steps
            .push(Box::new(RawPredicted::new(kind, raw, Arc::new(step))));
        self
    }

    /// Shows the component declared at run time as `component` between the
    /// values received on clients, as [`interpolated_with`](Self::interpolated_with)
    /// does for Rust types: its float fields (angles the short way round)
    /// move smoothly, `config.delay` in the past; its other fields are set
    /// when they arrive.
    ///
    /// # Panics
    /// If no component was declared under that name with `raw_component`,
    /// it has more than 32 float fields, or `config` isn't valid.
    #[must_use]
    pub fn raw_interpolated(mut self, component: &str, config: SnapshotConfig) -> Self {
        if let Err(e) = config.validate() {
            panic!("Replication::raw_interpolated: {e}");
        }
        let inner = self.declare();
        inner.shown_past(config.delay);
        let Some(kind) = inner.kinds.iter_mut().find(|k| k.name == component && k.raw.is_some()) else {
            panic!("Replication::raw_interpolated: no component `{component}` was declared with raw_component");
        };
        let raw = kind
            .raw
            .as_deref()
            .cloned()
            .unwrap_or_else(|| unreachable!("found by its layout"));
        kind.access = Box::new(RawInterpolated::new(raw, config, component));
        self
    }

    /// Things a player pushes and throws, for a component declared at run
    /// time as `component` ([`raw_component`](Self::raw_component)), as
    /// [`predicted_near`](Self::predicted_near) does for Rust types.
    ///
    /// # Panics
    /// If no component was declared under that name with `raw_component`, or
    /// `radius` isn't above 0.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    #[must_use]
    pub fn raw_predicted_near(mut self, component: &str, radius: f32) -> Self {
        assert!(
            radius > 0.0 && radius.is_finite(),
            "Replication::raw_predicted_near: a radius of {radius} reaches nothing; give one above 0"
        );
        let inner = self.declare();
        let kind = inner.kinds.iter().find(|k| k.name == component);
        let Some(id) = kind.and_then(|k| k.raw.as_deref()).map(|r| r.id) else {
            panic!("Replication::raw_predicted_near: no component `{component}` was declared with raw_component");
        };
        inner.reaches.push(near::Reach::of_raw(id, radius));
        self
    }

    /// The fields of the component declared as `name` with
    /// [`raw_component`](Self::raw_component), or `None` if none was: what
    /// bindings check before [`raw_predicted`](Self::raw_predicted) and
    /// [`raw_interpolated`](Self::raw_interpolated), instead of panicking.
    #[must_use]
    pub fn raw_fields(&self, name: &str) -> Option<&[RawField]> {
        let inner = self.inner.as_ref()?;
        let kind = inner.kinds.iter().find(|k| k.name == name)?;
        kind.raw.as_deref().map(|r| r.fields.as_slice())
    }

    /// The most float fields a component given to
    /// [`raw_interpolated`](Self::raw_interpolated) may have.
    pub const RAW_INTERPOLATED_FLOATS: usize = raw::MAX_INTERPOLATED_FLOATS;

    /// Whether an input type was declared, by [`input`](Self::input) or
    /// [`raw_input`](Self::raw_input).
    #[must_use]
    pub fn has_input(&self) -> bool {
        self.inner.as_ref().is_some_and(|i| i.inputs.is_some())
    }

    /// Whether the input type was declared with [`raw_input`](Self::raw_input).
    ///
    /// ```
    /// use ponko::net::{Quantize, RawField, RawType, Replication};
    /// let r = Replication::new().raw_input("Move", 4, vec![RawField::new("dx", 0, RawType::F32, Quantize::Exact)]);
    /// assert!(r.has_input() && r.has_raw_input() && r.raw_fields("Move").is_none());
    /// ```
    #[must_use]
    pub fn has_raw_input(&self) -> bool {
        self.inner.as_ref().is_some_and(|i| i.raw_inputs_ref().is_some())
    }

    /// The kind of the event declared as `name` with
    /// [`raw_event`](Self::raw_event): its index among the declared events,
    /// what [`RawEvent::kind`] gives. Bindings (C and C++) name events by
    /// it.
    ///
    /// ```
    /// let r = ponko::net::Replication::new().raw_event("Chat");
    /// assert_eq!(r.raw_event_kind("Chat"), Some(0));
    /// assert_eq!(r.raw_event_kind("Shout"), None);
    /// ```
    #[must_use]
    pub fn raw_event_kind(&self, name: &str) -> Option<u16> {
        let i = self.inner.as_ref()?.events.iter().position(|e| e.is_raw(name))?;
        u16::try_from(i).ok()
    }

    /// The name of the event kind `kind` declared with
    /// [`raw_event`](Self::raw_event), or `None` if `kind` is no such kind:
    /// the reverse of [`raw_event_kind`](Self::raw_event_kind).
    ///
    /// ```
    /// let r = ponko::net::Replication::new().raw_event("Chat");
    /// assert_eq!(r.raw_event_name(0), Some("Chat"));
    /// assert_eq!(r.raw_event_name(1), None);
    /// ```
    #[must_use]
    pub fn raw_event_name(&self, kind: u16) -> Option<&str> {
        match &self.inner.as_ref()?.events.get(usize::from(kind))?.delivery {
            Delivery::Raw(name) => Some(name),
            Delivery::Typed { .. } => None,
        }
    }

    // The running session.

    /// Whether replication is on (anything was declared).
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.inner.is_some()
    }

    /// Which side this game is, from the first tick on.
    #[must_use]
    pub fn role(&self) -> ReplicationRole {
        self.inner.as_ref().map_or(ReplicationRole::Off, |i| i.role)
    }

    /// This side's peer id: [`PeerId::HOST`] on the server, the id the
    /// server gave on a client (once it said hello).
    #[must_use]
    pub fn me(&self) -> Option<PeerId> {
        let inner = self.inner.as_ref()?;
        match inner.role {
            ReplicationRole::Server => Some(PeerId::HOST),
            ReplicationRole::Client => inner.client.me,
            ReplicationRole::Off => None,
        }
    }

    /// Client: whether the server accepted this client's declarations and
    /// sends it state. Always true on the server.
    #[must_use]
    pub fn is_joined(&self) -> bool {
        self.inner.as_ref().is_some_and(|i| match i.role {
            ReplicationRole::Server => true,
            ReplicationRole::Client => i.client.joined,
            ReplicationRole::Off => false,
        })
    }

    /// Client: why the session was refused (different declarations).
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.inner.as_ref()?.client.error.as_deref()
    }

    /// The newest server tick: this game's own on the server, the newest
    /// received on a client.
    #[must_use]
    pub fn server_tick(&self) -> u64 {
        self.inner.as_ref().map_or(0, |i| match i.role {
            ReplicationRole::Client => i.client.server_tick,
            _ => i.tick,
        })
    }

    /// This tick's input of the local player: sent to the server on a
    /// client (and predicted on its entities), applied to the host's own
    /// entities on the server. Set it every tick; a tick without one sends
    /// `I::default()` ("nothing pressed").
    ///
    /// # Panics
    /// If `I` isn't the declared input type ([`input`](Self::input)), or
    /// none was declared.
    pub fn set_input<I: Replicate>(&mut self, input: I) {
        let Some(inner) = self.inner.as_mut().filter(|i| i.inputs.is_some()) else {
            panic!(
                "Replication::set_input: no input type was declared; add `.input::<{}>()` to the Replication",
                crate::reflect::short_name(std::any::type_name::<I>())
            );
        };
        let role = inner.role;
        let inputs = inner.inputs_of::<I>();
        match role {
            ReplicationRole::Client => inputs.pending = Some(input),
            _ => inputs.local = Some(input),
        }
    }

    /// Server: the input of `peer` (or [`PeerId::HOST`]) applied last.
    ///
    /// # Panics
    /// If `I` isn't the declared input type.
    #[must_use]
    pub fn input_of<I: Replicate>(&self, peer: PeerId) -> Option<I> {
        let inputs = self.inner.as_ref()?.inputs.as_ref()?;
        match inputs.as_any().downcast_ref::<Inputs<I>>() {
            Some(i) => i.current.get(&peer).cloned(),
            None => panic!(
                "Replication::input_of: the input type is `{}`, not `{}`; read it with the declared input type",
                inputs.name(),
                std::any::type_name::<I>()
            ),
        }
    }

    /// This tick's input as bytes, for an input declared with
    /// [`raw_input`](Self::raw_input), as [`set_input`](Self::set_input)
    /// does for Rust types. Bytes past the declared size are ignored,
    /// missing ones are zero.
    ///
    /// # Panics
    /// If no input was declared with `raw_input`.
    pub fn set_raw_input(&mut self, bytes: &[u8]) {
        let Some(inner) = self.inner.as_mut() else {
            panic!("Replication::set_raw_input: no input was declared; add `.raw_input(..)` to the Replication");
        };
        let role = inner.role;
        let Some(inputs) = inner.raw_inputs() else {
            panic!("Replication::set_raw_input: the input wasn't declared with raw_input");
        };
        let input = inputs.proto.with_bytes(bytes);
        match role {
            ReplicationRole::Client => inputs.pending = Some(input),
            _ => inputs.local = Some(input),
        }
    }

    /// Server: the bytes of the input of `peer` (or [`PeerId::HOST`])
    /// applied last, for an input declared with [`raw_input`](Self::raw_input).
    #[must_use]
    pub fn raw_input_of(&self, peer: PeerId) -> Option<&[u8]> {
        let raw = self.inner.as_ref()?.raw_inputs_ref()?;
        raw.current.get(&peer).map(|v| v.bytes.as_slice())
    }

    /// The entity with net id `id` on this side, if there is one.
    #[must_use]
    pub fn entity(&self, id: NetId) -> Option<Entity> {
        let inner = self.inner.as_ref()?;
        match inner.role {
            ReplicationRole::Client => inner.client.entity(id),
            _ => inner.server.entity(id.0),
        }
    }

    /// Sends `event` to the server: it arrives, after the ones sent before
    /// it, unless the connection ends. On the server
    /// itself (the host's own player, or offline) it arrives there too, at
    /// the start of the next tick.
    ///
    /// # Panics
    /// If `T` isn't a declared event ([`event`](Self::event)), or the value
    /// doesn't serialize or takes more than [`MAX_EVENT_BYTES`].
    pub fn to_server<T: Serialize + 'static>(&mut self, event: &T) {
        self.declare().queue_event(Target::Server, event);
    }

    /// Server: sends `event` to one client. To [`PeerId::HOST`] it reaches
    /// the host's own player (this game, next tick). Does nothing on a client.
    ///
    /// # Panics
    /// As [`to_server`](Self::to_server).
    pub fn to_client<T: Serialize + 'static>(&mut self, peer: PeerId, event: &T) {
        let inner = self.declare();
        if inner.role != ReplicationRole::Client {
            inner.queue_event(Target::Client(peer), event);
        }
    }

    /// Server: sends `event` to every client that joined. Not to the host's
    /// own player: the server knows what it sent. Does nothing on a client.
    ///
    /// # Panics
    /// As [`to_server`](Self::to_server).
    pub fn to_clients<T: Serialize + 'static>(&mut self, event: &T) {
        let inner = self.declare();
        if inner.role != ReplicationRole::Client {
            inner.queue_event(Target::Clients, event);
        }
    }

    /// Sends a raw event's bytes to the server, as [`to_server`](Self::to_server)
    /// does a typed one.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`] if `name` isn't a declared raw event
    /// ([`raw_event`](Self::raw_event)), [`ErrorKind::Limit`] past
    /// [`MAX_EVENT_BYTES`]. Nothing is sent then.
    pub fn to_server_raw(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.inner {
            Some(inner) => inner.queue_raw(Target::Server, name, bytes),
            None => Err(undeclared_raw(name)),
        }
    }

    /// Server: sends a raw event's bytes to one client, as
    /// [`to_client`](Self::to_client) does a typed one. Does nothing on a
    /// client.
    ///
    /// # Errors
    /// As [`to_server_raw`](Self::to_server_raw).
    pub fn to_client_raw(&mut self, peer: PeerId, name: &str, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.inner {
            Some(inner) if inner.role == ReplicationRole::Client => inner.check_raw(name),
            Some(inner) => inner.queue_raw(Target::Client(peer), name, bytes),
            None => Err(undeclared_raw(name)),
        }
    }

    /// Server: sends a raw event's bytes to every client that joined, as
    /// [`to_clients`](Self::to_clients) does a typed one. Does nothing on
    /// a client.
    ///
    /// # Errors
    /// As [`to_server_raw`](Self::to_server_raw).
    pub fn to_clients_raw(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.inner {
            Some(inner) if inner.role == ReplicationRole::Client => inner.check_raw(name),
            Some(inner) => inner.queue_raw(Target::Clients, name, bytes),
            None => Err(undeclared_raw(name)),
        }
    }

    /// Server: where `peer` looks from, for interest (a spectator camera);
    /// `None` goes back to its owned entities' positions, and stays where it
    /// is while it owns none.
    pub fn set_viewer(&mut self, peer: PeerId, position: Option<Vec3>) {
        if let Some(conn) = self.inner.as_mut().and_then(|i| i.server.clients.get_mut(&peer)) {
            conn.viewer = position;
        }
    }

    /// Server: the clients that joined, in id order.
    #[must_use]
    pub fn clients(&self) -> Vec<PeerId> {
        self.inner.as_ref().map_or_else(Vec::new, |i| {
            i.server
                .clients
                .iter()
                .filter(|(_, c)| c.ready)
                .map(|(p, _)| *p)
                .collect()
        })
    }

    /// Server: what was sent to `peer`.
    #[must_use]
    pub fn peer_stats(&self, peer: PeerId) -> Option<PeerStats> {
        Some(self.inner.as_ref()?.server.clients.get(&peer)?.stats)
    }

    /// Server: how it resends to `peer` (what went again, and why, and the
    /// timeout now); `None` if no such client.
    ///
    /// ```
    /// let replication = ponko::net::Replication::new();
    /// assert!(replication.resend_stats(ponko::net::PeerId::HOST).is_none());
    /// ```
    #[must_use]
    pub fn resend_stats(&self, peer: PeerId) -> Option<ResendStats> {
        let inner = self.inner.as_ref()?;
        inner.server.resend_stats(peer, inner.hz)
    }

    /// Client: what was received and predicted.
    #[must_use]
    pub fn client_stats(&self) -> ClientStats {
        self.inner
            .as_ref()
            .map_or_else(ClientStats::default, |i| i.client.stats)
    }

    // Engine hooks.

    /// Start of a simulation tick, before any system: takes what arrived
    /// (state, acknowledgements, inputs, events) and delivers events.
    pub(crate) fn begin_tick(
        &mut self,
        endpoint: Option<&mut NetMessages>,
        world: &mut World,
        events: &mut Events,
        tick: u64,
        hz: f64,
        away: bool,
    ) {
        self.follow_session(endpoint.as_deref(), world, away);
        let Some(inner) = &mut self.inner else { return };
        if let Some(inputs) = &inner.inputs {
            inputs.undraw(world);
        }
        inner.tick = tick;
        inner.hz = hz;
        if let Some(m) = endpoint.as_deref() {
            inner.pause.tick(m.clock().as_secs_f64(), 1.0 / hz.max(1.0));
        }
        if let Some(inputs) = &mut inner.inputs {
            inputs.set_time(inner.level_tick, hz.max(1.0));
        }
        match (inner.role, endpoint) {
            (ReplicationRole::Client, Some(m)) => {
                inner.local_time = tick as f64 / hz + inner.pause.missed;
                inner.client_begin(m, world, events);
            }
            (ReplicationRole::Server, endpoint) => inner.server_begin(endpoint, events),
            _ => {}
        }
    }

    /// Once a frame, before its ticks: a paused game still hears the others.
    pub(crate) fn go_on_in_a_pause(&mut self, m: &mut NetMessages, world: &mut World, events: &mut Events) {
        if let Some(inner) = &mut self.inner {
            inner.go_on_in_a_pause(m, world, events);
        }
    }

    /// Takes the side the endpoint gives: a client, or the server when it
    /// hosts or the game is played alone. `away`: no game runs here, the
    /// player left it or hasn't entered the next one.
    pub(crate) fn follow_session(&mut self, endpoint: Option<&NetMessages>, world: &mut World, away: bool) {
        let Some(inner) = &mut self.inner else { return };
        let role = match endpoint {
            Some(m) if !m.is_host() => ReplicationRole::Client,
            None if away => ReplicationRole::Off,
            _ => ReplicationRole::Server,
        };
        if role != inner.role || inner.over {
            inner.switch(role, world);
        }
    }

    /// The game that runs here is over: its shared things go before the
    /// next one begins, even in the same frame.
    pub(crate) fn end_session(&mut self) {
        if let Some(inner) = &mut self.inner {
            inner.over = inner.role != ReplicationRole::Off;
        }
    }

    /// Client: how long ago interpolated components are shown, seconds,
    /// beside the way here.
    pub(crate) fn interpolation_delay(&self) -> Option<f64> {
        let inner = self.inner.as_ref()?;
        inner.past.filter(|_| inner.role == ReplicationRole::Client)
    }

    /// Which build this is: two that differ can't play together.
    pub(crate) fn version(&self) -> u64 {
        self.inner.as_ref().map_or(0, |i| i.schema_hash())
    }

    /// Before setup: shared resources exist.
    pub(crate) fn prepare(&mut self, world: &mut World) {
        if let Some(inner) = &mut self.inner {
            inner.resources.iter_mut().for_each(|r| r.prepare(world));
        }
    }

    /// What the player at this machine owns.
    pub(crate) fn mine(&self) -> &[Entity] {
        self.inner.as_ref().map_or(&[], |i| &i.mine)
    }

    /// Server: whether `peer` declares the same things and was let in.
    pub(crate) fn is_ready(&self, peer: PeerId) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|i| i.server.clients.get(&peer).is_some_and(|c| c.ready))
    }

    /// The game replaced the world (it loaded a level): a client's replicas
    /// are put back at once. Without this call it happens at the end of the
    /// tick.
    pub(crate) fn world_replaced(&mut self, world: &mut World) {
        match &mut self.inner {
            Some(inner) if inner.role == ReplicationRole::Client => inner.follow_world(world),
            Some(inner) if inner.role == ReplicationRole::Server => inner.left_level(),
            _ => {}
        }
    }

    /// The level the predicted steps ask, if some do.
    pub(crate) fn grounds(&mut self) -> Option<&mut walk::Grounds> {
        let inner = self.inner.as_mut().filter(|i| i.role != ReplicationRole::Off)?;
        inner.inputs.as_mut()?.grounds()
    }

    /// The time of the level in the tick that begins now, as the player here
    /// sees it, in seconds; `None` without replication.
    pub(crate) fn level_time(&self) -> Option<f64> {
        let inner = self.inner.as_ref()?;
        match (inner.role, &inner.inputs) {
            (ReplicationRole::Client, Some(inputs)) if inputs.asks_level() => Some(inputs.next_time()),
            (ReplicationRole::Server, _) => Some(f64::from(inner.level_tick) / inner.hz.max(1.0)),
            _ => None,
        }
    }

    /// End of a simulation tick, after every system: the server applies
    /// inputs and sends state; a client predicts and sends its input.
    pub(crate) fn end_tick(&mut self, endpoint: Option<&mut NetMessages>, world: &mut World) {
        let Some(inner) = &mut self.inner else { return };
        match (inner.role, endpoint) {
            (ReplicationRole::Client, Some(m)) => inner.client_end(m, world),
            (ReplicationRole::Server, endpoint) => inner.server_end(endpoint, world),
            // Nobody is there, or will be, to take them.
            _ => inner.outbox.clear(),
        }
    }

    /// Server: the round trip to `peer` the resend timeout is set by, in
    /// ticks (smoothed).
    #[cfg(test)]
    pub(crate) fn peer_rtt_ticks(&self, peer: PeerId) -> Option<f32> {
        self.inner.as_ref()?.server.clients.get(&peer)?.rtt_ticks()
    }

    /// Server: when unacknowledged records go again (tests turn a rule
    /// off to show what it does).
    #[cfg(test)]
    pub(crate) fn set_resend_rules(&mut self, rules: server::ResendRules) {
        if let Some(inner) = &mut self.inner {
            inner.server.rules = rules;
        }
    }

    /// Server: the resend timeout to `peer` now, in ticks (after backing
    /// off), and the reordering it tolerates before calling a packet lost.
    #[cfg(test)]
    pub(crate) fn peer_resend_ticks(&self, peer: PeerId) -> Option<(u32, u32)> {
        let inner = self.inner.as_ref()?;
        inner.server.clients.get(&peer).map(|c| c.resend_state(inner.hz))
    }

    /// Server: the ids waiting to be read in full.
    #[cfg(test)]
    pub(crate) fn server_pending(&self) -> usize {
        self.inner.as_ref().map_or(0, |i| i.server.pending())
    }

    /// Server: the net ids whose replicated values changed in the last tick.
    #[cfg(test)]
    pub(crate) fn server_changed(&self) -> Vec<u32> {
        let mut ids = self
            .inner
            .as_ref()
            .map_or_else(Vec::new, |i| i.server.changed().to_vec());
        ids.sort_unstable();
        ids
    }

    /// Server: the world tick up to which replication has read the
    /// replicated components' changes. Removal logs are kept from there on.
    pub(crate) fn changes_seen(&self, world: &World) -> Option<ponko_ecs::Tick> {
        let inner = self.inner.as_ref()?;
        (inner.role == ReplicationRole::Server)
            .then(|| inner.server.changes_seen(world))
            .flatten()
    }

    /// Once a frame, after the ticks: shows interpolated kinds at the
    /// frame's time (`alpha` of a tick past the last one).
    pub(crate) fn frame(&mut self, world: &mut World, alpha: f64) {
        let Some(inner) = &mut self.inner else { return };
        if inner.role == ReplicationRole::Client && inner.client.joined {
            let now = inner.local_time + alpha / inner.hz.max(1.0);
            inner.client.sample(world, &inner.kinds, now);
        }
        let now = (inner.tick as f64 + alpha) / inner.hz.max(1.0);
        let dt = (now - inner.drawn_at).clamp(0.0, 1.0);
        inner.drawn_at = now;
        if let Some(inputs) = &inner.inputs {
            inputs.draw(world, alpha as f32, dt as f32);
        }
    }
}

// `ctx.net` moves between threads with the game.
const _: fn() = || {
    fn check<T: Send + Sync>() {}
    check::<Replication>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    /// Events a game sends, for their size on the wire.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    struct Hit {
        target: NetId,
        damage: f32,
        at: glam::Vec2,
        critical: bool,
    }

    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    struct Chat {
        text: String,
    }

    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    enum Pickup {
        Coin(u32),
        Key { door: u16 },
    }

    /// The `EVENT` message as it was sent before (JSON payload, then a
    /// fixed 2-byte type and 8-byte tick), for comparison.
    fn json_message<T: Serialize>(event: &T) -> usize {
        1 + 2 + 8 + serde_json::to_vec(event).unwrap().len()
    }

    fn binary_message<T: Serialize>(event: &T, tick: u64) -> Vec<u8> {
        event_messages(3, tick, &encode_event(event).unwrap())[0].to_vec()
    }

    fn round_trip<T: Serialize + DeserializeOwned + Send + Sync + Clone + PartialEq + std::fmt::Debug + 'static>(
        event: &T,
        tick: u64,
    ) -> usize {
        let message = binary_message(event, tick);
        let (index, back_tick, payload) = read_event(&message[1..]).expect("a whole message");
        assert_eq!((index, back_tick), (3, tick));
        let mut events = Events::default();
        assert!(deliver_event::<T>(&mut events, PeerId::HOST, back_tick, payload));
        let got: Vec<T> = events.read::<NetEvent<T>>().iter().map(|e| e.event.clone()).collect();
        assert_eq!(got, std::slice::from_ref(event));
        message.len()
    }

    #[test]
    fn events_travel_in_binary_and_arrive_unchanged() {
        let tick = 54_321; // 15 minutes at 60 Hz
        let hit = Hit {
            target: NetId::from_index(417),
            damage: 12.5,
            at: glam::vec2(-153.27, 88.06),
            critical: true,
        };
        let chat = Chat { text: "gg".into() };
        let pickups = [Pickup::Coin(25), Pickup::Key { door: 7 }];
        let rows = [
            ("Hit", round_trip(&hit, tick), json_message(&hit)),
            ("Chat", round_trip(&chat, tick), json_message(&chat)),
            ("Pickup::Coin", round_trip(&pickups[0], tick), json_message(&pickups[0])),
            ("Pickup::Key", round_trip(&pickups[1], tick), json_message(&pickups[1])),
        ];
        for (name, binary, json) in rows {
            println!("{name}: {binary} bytes per event (JSON: {json})");
            assert!(binary < json, "{name}: {binary} bytes in binary, {json} as JSON");
        }
    }

    #[test]
    fn events_with_maps_keyed_by_tuples_travel() {
        // JSON needs string keys, so these couldn't be sent before.
        let grid: std::collections::BTreeMap<(u8, u8), u8> = [((1, 2), 3), ((4, 5), 6)].into();
        assert!(serde_json::to_vec(&grid).is_err());
        round_trip(&grid, 7);
    }

    #[test]
    fn events_that_dont_decode_are_dropped() {
        let message = binary_message(&Chat { text: "gg".into() }, 1);
        let (_, tick, payload) = read_event(&message[1..]).unwrap();
        let mut events = Events::default();
        assert!(!deliver_event::<Hit>(&mut events, PeerId::HOST, tick, payload));
        assert!(events.read::<NetEvent<Hit>>().is_empty());
        assert_eq!(read_event(&[0x80]), None, "a varint cut short");
    }

    /// A field left out when empty: fine in JSON, not by position.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    struct Sparse {
        #[serde(skip_serializing_if = "Option::is_none", default)]
        note: Option<u32>,
        value: u32,
    }

    #[test]
    fn events_that_leave_out_fields_are_dropped_not_misread() {
        let message = binary_message(&Sparse { note: None, value: 9 }, 1);
        let (_, tick, payload) = read_event(&message[1..]).unwrap();
        let mut events = Events::default();
        assert!(!deliver_event::<Sparse>(&mut events, PeerId::HOST, tick, payload));
        // With the field there, it arrives.
        assert_eq!(
            round_trip(
                &Sparse {
                    note: Some(1),
                    value: 9
                },
                1
            ),
            6
        );
    }

    #[test]
    fn event_varints_round_trip_at_their_edges() {
        for value in [0, 1, 127, 128, 16_383, 16_384, u64::from(u32::MAX), u64::MAX] {
            let mut out = Vec::new();
            push_varint(&mut out, value);
            assert_eq!(take_varint(&out), Some((value, &[][..])), "{value}");
        }
    }
}
