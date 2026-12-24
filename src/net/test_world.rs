//! An [`Engine`] small enough to read, for the tests of the protocols: a
//! world remembers which components and resources count ([`TestWorld`]),
//! each at most two numbers, and is hashed, saved and loaded by them. The
//! engine's own (`EngineWorld`) is tested through games, in `tests/net_*.rs`.

use ponko_ecs::{Component, Entity, World};

use super::engine::{Engine, HashParts, NoEngine, Pending, Work, WorldCopy};
use super::join::{Arrival, JoinState, Payload};

/// A value made of two numbers.
pub(super) trait Plain: Copy + Send + Sync + 'static {
    /// What a check calls it.
    const NAME: &'static str;
    fn put(self) -> [u64; 2];
    fn take(words: [u64; 2]) -> Self;
}

/// Says how a type is written: `plain!(Unit, |u| [...], |w| Unit { ... })`.
macro_rules! plain {
    ($t:ty, $put:expr, $take:expr) => {
        impl $crate::net::test_world::Plain for $t {
            const NAME: &'static str = stringify!($t);
            fn put(self) -> [u64; 2] {
                let put: fn($t) -> [u64; 2] = $put;
                put(self)
            }
            fn take(words: [u64; 2]) -> Self {
                let take: fn([u64; 2]) -> $t = $take;
                take(words)
            }
        }
    };
}
pub(super) use plain;

/// Every value of a kind, with its entity (a resource's is made up).
type Rows = Vec<(Entity, [u64; 2])>;

#[derive(Clone)]
struct Kind {
    name: String,
    rows: fn(&World) -> Rows,
    set: fn(&mut World, Entity, [u64; 2]),
    register: fn(&mut World),
}

/// The kinds of values that count in a world.
#[derive(Clone, Default)]
struct Kinds(Vec<Kind>);

pub(super) trait TestWorld {
    /// `T` counts from now on.
    fn count<T: Plain + Component>(&mut self);
    /// The resource `T` counts from now on.
    fn count_resource<T: Plain>(&mut self);
    /// The world's hash.
    fn hash(&self) -> u64;
    /// Everything that counts, for [`load`](Self::load).
    fn save(&self) -> Vec<u8>;
    /// Replaces the world's entities with those saved.
    fn load(&mut self, save: &[u8]) -> Result<(), String>;
}

fn kinds(world: &World) -> Vec<Kind> {
    world.get_resource::<Kinds>().cloned().unwrap_or_default().0
}

fn add(world: &mut World, kind: Kind) {
    (kind.register)(world);
    let mut all = kinds(world);
    all.push(kind);
    world.insert_resource(Kinds(all));
}

impl TestWorld for World {
    fn count<T: Plain + Component>(&mut self) {
        add(
            self,
            Kind {
                name: T::NAME.into(),
                rows: |w| {
                    let mut rows = Rows::new();
                    w.query_ref::<(Entity, &T)>().for_each(|(e, v)| rows.push((e, v.put())));
                    rows
                },
                set: |w, e, words| {
                    if !w.spawn_at(e, (T::take(words),)) {
                        w.insert(e, T::take(words));
                    }
                },
                register: |w| {
                    w.register::<T>();
                },
            },
        );
    }

    fn count_resource<T: Plain>(&mut self) {
        add(
            self,
            Kind {
                name: format!("resource:{}", T::NAME),
                rows: |w| {
                    w.get_resource::<T>()
                        .map(|v| (Entity::from_bits(0), v.put()))
                        .into_iter()
                        .collect()
                },
                set: |w, _, words| w.insert_resource(T::take(words)),
                register: |_| {},
            },
        );
    }

    fn hash(&self) -> u64 {
        TestEngine.hash(self).total
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for kind in kinds(self) {
            let rows = (kind.rows)(self);
            out.extend_from_slice(&(rows.len() as u64).to_le_bytes());
            for (e, [a, b]) in rows {
                for word in [e.to_bits(), a, b] {
                    out.extend_from_slice(&word.to_le_bytes());
                }
            }
        }
        out
    }

    fn load(&mut self, save: &[u8]) -> Result<(), String> {
        let mut words = save.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w));
        let mut next = || words.next().ok_or("a short save");
        let kinds = kinds(self);
        self.reset();
        for kind in &kinds {
            (kind.register)(self);
            for _ in 0..next()? {
                let (e, value) = (Entity::from_bits(next()?), [next()?, next()?]);
                (kind.set)(self, e, value);
            }
        }
        self.insert_resource(Kinds(kinds));
        Ok(())
    }
}

/// SplitMix64's finalizer.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The [`Engine`] of [`TestWorld`]s.
pub(super) struct TestEngine;

impl Engine for TestEngine {
    fn hash(&self, world: &World) -> HashParts {
        let mut parts: Vec<(String, u64)> = Vec::new();
        for kind in kinds(world) {
            let sum = (kind.rows)(world).iter().fold(0u64, |sum, &(e, [a, b])| {
                sum.wrapping_add(mix(mix(mix(e.to_bits() + 1) ^ a).wrapping_add(b)))
            });
            if sum != 0 {
                parts.push((kind.name, sum));
            }
        }
        parts.sort_unstable();
        HashParts {
            total: mix(parts.iter().fold(1u64, |t, (_, sum)| t.wrapping_add(*sum))),
            parts,
        }
    }

    fn copy(&self, world: &World) -> Box<dyn FnOnce() -> WorldCopy + Send> {
        let (hash, save, mut arrangement) = (Engine::hash(self, world), world.save(), Vec::new());
        world.save_arrangement(&mut arrangement);
        Box::new(|| WorldCopy {
            hash,
            state: Ok((save, arrangement)),
        })
    }

    fn spawn(&self, work: Work) -> Pending {
        NoEngine.spawn(work)
    }
}

/// Loads what a joiner downloaded, as the engine does.
pub(super) fn load(world: &mut World, arrival: &Arrival, game: Option<&mut dyn JoinState>) -> Result<(), String> {
    match (&arrival.payload, game) {
        (Payload::Game(bytes), Some(game)) => Ok(game.restore(world, bytes)?),
        (Payload::World { save, arrangement }, None) => {
            world.load(save)?;
            world.restore_arrangement(arrangement).map_err(|e| e.to_string())
        }
        _ => Err("another kind of state than this peer takes".into()),
    }
}
