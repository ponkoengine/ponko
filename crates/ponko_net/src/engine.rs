//! What a [`Lockstep`](super::Lockstep) session asks of the engine about the
//! world: its hash, to compare peers, and a copy of it, for a player who
//! joins. Only this names the engine's reflection and jobs, so the protocol
//! itself runs (and is tested) without either.

use ponko_ecs::World;

/// Work for a background thread that ends in some bytes.
pub type Work = Box<dyn FnOnce() -> Vec<u8> + Send>;

/// Gives the bytes of [`Work`] once it is done, and `None` until then.
pub type Pending = Box<dyn FnMut() -> Option<Vec<u8>> + Send>;

/// The engine, as a session needs it.
pub trait Engine: Sync {
    /// Hashes `world` part by part.
    fn hash(&self, world: &World) -> HashParts;

    /// Copies `world`, on the game thread. What it returns turns the copy
    /// into bytes, wherever [`spawn`](Self::spawn) runs it.
    fn copy(&self, world: &World) -> Box<dyn FnOnce() -> WorldCopy + Send>;

    /// Runs `work` off the game thread.
    fn spawn(&self, work: Work) -> Pending;
}

/// A copy of a world, encoded.
pub struct WorldCopy {
    /// Its hash.
    pub hash: HashParts,
    /// The world's save and its arrangement
    /// ([`World::save_arrangement`]), or why it can't be saved.
    pub state: Result<(Vec<u8>, Vec<u8>), String>,
}

/// A hash of a world (or of the game's own state), part by part: the
/// engine's `WorldHashParts`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HashParts {
    /// The hash of everything.
    pub total: u64,
    /// Each part that has a value, with its hash.
    pub parts: Vec<(String, u64)>,
}

impl HashParts {
    /// The names of the parts whose hashes differ between `self` and
    /// `other`, or that only one of them has; empty when the totals match.
    #[must_use]
    pub fn differing(&self, other: &HashParts) -> Vec<String> {
        if self.total == other.total {
            return Vec::new();
        }
        let find = |parts: &[(String, u64)], name: &str| parts.iter().find(|(n, _)| n == name).map(|&(_, h)| h);
        let mut names: Vec<String> = self
            .parts
            .iter()
            .filter(|(name, hash)| find(&other.parts, name) != Some(*hash))
            .map(|(name, _)| name.clone())
            .collect();
        names.extend(
            other
                .parts
                .iter()
                .filter(|(name, _)| find(&self.parts, name).is_none())
                .map(|(name, _)| name.clone()),
        );
        names
    }
}

/// No engine: every world is the same to it. What a session has until
/// [`Lockstep::begin`](super::Lockstep::begin) gives it the real one.
pub struct NoEngine;

impl Engine for NoEngine {
    fn hash(&self, _world: &World) -> HashParts {
        HashParts::default()
    }
    fn copy(&self, _world: &World) -> Box<dyn FnOnce() -> WorldCopy + Send> {
        Box::new(|| WorldCopy {
            hash: HashParts::default(),
            state: Ok(Default::default()),
        })
    }
    fn spawn(&self, work: Work) -> Pending {
        let mut done = Some(work());
        Box::new(move || done.take())
    }
}

/// The [`Engine`] a session was given.
#[derive(Clone, Copy)]
pub(super) struct Given(pub(super) &'static dyn Engine);

impl Default for Given {
    fn default() -> Self {
        Self(&NoEngine)
    }
}

impl std::fmt::Debug for Given {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Engine")
    }
}
