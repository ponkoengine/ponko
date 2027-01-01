//! What a game is between two ticks: what [`Rewind`](super::Rewind) keeps,
//! and what a [`GameRollback`](crate::net::GameRollback) goes back to.

use crate::events::EventsState;
use ponko_ecs::WorldSnapshot;

/// The engine and the game before one tick. The game loop saves and loads it
/// (`src/game/moments.rs`).
#[derive(Default)]
pub(crate) struct GameState {
    /// The simulation tick this is the state before.
    pub(crate) tick: u64,
    pub(crate) world: WorldSnapshot,
    pub(crate) events: EventsState,
    pub(crate) sequences: crate::sequence::SequencesState,
    #[cfg(feature = "physics")]
    pub(crate) physics: crate::physics::PhysicsState,
    #[cfg(feature = "physics3d")]
    pub(crate) physics3d: crate::physics3d_impl::Physics3DState,
    /// The world's hash, on the ticks a rollback session compares.
    pub(crate) hash: Option<u64>,
    /// How many change ticks before the save each simulation system last
    /// finished (`None`: not yet in this world), so that a tick run again
    /// shows its change filters what they saw the first time.
    pub(crate) seen: Vec<Option<u64>>,
    /// The same for the hierarchy's last update.
    pub(crate) links: Option<u64>,
}

impl GameState {
    /// About how many bytes it holds on the heap: the world, the events,
    /// the sequences and the physics, without what the components own themselves.
    pub(crate) fn heap_bytes(&self) -> usize {
        let bytes = self.world.heap_bytes() + self.events.heap_bytes() + self.sequences.heap_bytes();
        #[cfg(feature = "physics")]
        let bytes = bytes + self.physics.heap_bytes();
        #[cfg(feature = "physics3d")]
        let bytes = bytes + self.physics3d.heap_bytes();
        bytes
    }
}
