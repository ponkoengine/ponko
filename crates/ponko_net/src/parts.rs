//! The pieces `Replication` is built from, for a game
//! that writes its own protocol over [`NetMessages`](super::NetMessages).
//!
//! **Experimental**: these may change in any release (`STABILITY.md`). An
//! ordinary game declares what to replicate and needs none of them; see
//! [Parts for your own protocol](https://ponko.dev/guide/net-parts.html).
//!
//! | Part | For |
//! |---|---|
//! | [`SnapshotStream`], [`NetSnapshots`], [`ClockSync`] | Show remote entities a little in the past, smoothly |
//! | [`Prediction`], [`InputQueue`], [`Smoothing`] | Move the player's own entity at once and correct it |
//! | [`Interest`] | Send each peer only what is near it |
//! | [`Authority`], [`UpdateStamp`], [`LatestWins`] | Who may change what, and which update is newer |

use std::collections::HashMap;

pub use super::interest::{
    Interest, InterestChange, InterestChangeKind, InterestEntity, InterestEntry, InterestViewer,
};
pub use super::prediction::{
    InputPush, InputQueue, InputStats, Prediction, PredictionStats, Reconciled, Smooth, Smoothing,
};
pub use super::sequence::{Authority, AuthorityCheck, LatestWins, UpdateStamp, seq_diff, seq_newer};
pub use super::snapshots::{
    ClockSync, Pose, SnapshotBuffer, SnapshotPush, SnapshotSample, SnapshotState, SnapshotStream,
};

/// The incoming [`Pose`] snapshots of every remote entity, keyed by the id
/// your packets carry; keep it in a resource. One [`SnapshotStream`] per
/// entity plus a [`LatestWins`] filter for duplicate and late packets, so a
/// message handler is `accept`, `stream(id).push`, and drawing is `sample`.
/// The wire format stays yours.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
/// let mut snapshots = NetSnapshots::default();
/// // From a decoded packet: entity 7, its stamp, the sender's clock, yours.
/// for n in 0u16..10 {
///     let (sent, arrived) = (500.0 + f64::from(n) * 0.05, f64::from(n) * 0.05 + 0.04);
///     if snapshots.accept(7, UpdateStamp { epoch: 0, seq: n }) {
///         snapshots.stream(7).push(sent, arrived, Pose::at(vec3(f32::from(n), 0.0, 0.0)));
///     }
/// }
/// assert!(!snapshots.accept(7, UpdateStamp { epoch: 0, seq: 3 })); // late
/// // Every frame, with the same clock (`ctx.time.elapsed()` in a game):
/// let shown = snapshots.sample(7, 0.44).unwrap();
/// assert!((shown.value.position.x - 6.0).abs() < 0.01);
/// assert!(snapshots.sample(8, 0.44).is_none());
/// snapshots.remove(7); // the entity despawned
/// assert!(snapshots.is_empty());
/// ```
#[derive(Debug, Default)]
pub struct NetSnapshots {
    streams: HashMap<u64, SnapshotStream<Pose>>,
    newest: LatestWins<u64>,
}

impl NetSnapshots {
    /// Whether an update for `id` with this stamp is newer than every one
    /// accepted before (see [`LatestWins::accept`]): false for duplicates
    /// and packets that arrive late.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// assert!(snapshots.accept(1, UpdateStamp { epoch: 0, seq: 5 }));
    /// assert!(!snapshots.accept(1, UpdateStamp { epoch: 0, seq: 5 }));
    /// ```
    pub fn accept(&mut self, id: u64, stamp: UpdateStamp) -> bool {
        self.newest.accept(id, stamp)
    }

    /// The stream of `id`, made on first use: push each accepted update
    /// into it with [`SnapshotStream::push`].
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// snapshots.stream(1).push(0.0, 0.0, Pose::default());
    /// assert_eq!(snapshots.len(), 1);
    /// ```
    pub fn stream(&mut self, id: u64) -> &mut SnapshotStream<Pose> {
        self.streams.entry(id).or_default()
    }

    /// The stream of `id`, if it has one.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// assert!(NetSnapshots::default().get(1).is_none());
    /// ```
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&SnapshotStream<Pose>> {
        self.streams.get(&id)
    }

    /// Where to show `id` at local time `now` ([`SnapshotStream::sample`]);
    /// `None` if nothing arrived for it yet.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// snapshots.stream(1).push(0.0, 0.0, Pose::at(vec3(2.0, 0.0, 0.0)));
    /// assert_eq!(snapshots.sample(1, 1.0).unwrap().value.position.x, 2.0);
    /// ```
    #[must_use]
    pub fn sample(&self, id: u64, now: f64) -> Option<SnapshotSample<Pose>> {
        self.streams.get(&id)?.sample(now)
    }

    /// Forgets `id`: its stream and its newest stamp. True if it had a stream.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// snapshots.stream(1);
    /// assert!(snapshots.remove(1) && !snapshots.remove(1));
    /// ```
    pub fn remove(&mut self, id: u64) -> bool {
        self.newest.forget(&id);
        self.streams.remove(&id).is_some()
    }

    /// Forgets every entity (leaving a session).
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// snapshots.stream(1);
    /// snapshots.clear();
    /// assert!(snapshots.is_empty());
    /// ```
    pub fn clear(&mut self) {
        self.newest.clear();
        self.streams.clear();
    }

    /// The ids that have a stream, in no particular order.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// # use ponko::{net::parts::{NetSnapshots, Pose, UpdateStamp}, prelude::*};
    /// let mut snapshots = NetSnapshots::default();
    /// snapshots.stream(4);
    /// assert_eq!(snapshots.ids().collect::<Vec<_>>(), [4]);
    /// ```
    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.streams.keys().copied()
    }

    /// How many entities have a stream.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert_eq!(ponko::net::parts::NetSnapshots::default().len(), 0);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.streams.len()
    }

    /// Whether no entity has a stream.
    ///
    /// ```
    /// # use ponko_net::ponko;
    /// assert!(ponko::net::parts::NetSnapshots::default().is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.streams.is_empty()
    }
}
