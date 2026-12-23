//! The entities a [`LargeTerrain`](super::LargeTerrain), a
//! [`Planet`](crate::planet::Planet) and a [`FarTerrain`](super::FarTerrain)
//! draw with. They belong to the terrain, which makes them from data it
//! keeps outside the world, so they are derived entities
//! ([`World::spawn_derived`]): in no save and no world hash, and their
//! number changes no other entity's id. After a load it makes them again.
//! A rollback may bring back some that the terrain is done with and drop
//! others: then it makes them again too ([`Owned`]).

use std::sync::atomic::{AtomicU64, Ordering};

use ponko_ecs::{Component, Entity, World};

use super::{Mesh, Model, ShadowMesh};
use crate::camera::RenderLayers;
use crate::d3::Transform as Transform3D;
use crate::reflect::NotSaved;

/// On every entity of a terrain: whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component)]
pub(crate) struct Ground(u64);

/// For each terrain, how often it changed its entities so far. A resource
/// that world snapshots hold: when a rollback takes the world to before a
/// change, the count goes back too, and the terrain sees that.
#[derive(Default)]
pub(crate) struct GroundVersions(Vec<(u64, u64)>);

impl Clone for GroundVersions {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
    fn clone_from(&mut self, from: &Self) {
        self.0.clone_from(&from.0);
    }
}

/// What a terrain knows of its entities in the world.
#[derive(Debug)]
pub(crate) struct Owned {
    /// Its number among the terrains of the process.
    owner: u64,
    /// How often it changed them, as [`GroundVersions`] has it.
    version: u64,
    /// The world they are in, see [`entities_replaced`](crate::reflect::entities_replaced).
    world: Option<(u64, u64)>,
}

/// A copy of a terrain is another terrain.
impl Clone for Owned {
    fn clone(&self) -> Self {
        Self {
            world: self.world,
            ..Self::new()
        }
    }
}

impl Owned {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            owner: NEXT.fetch_add(1, Ordering::Relaxed),
            version: 0,
            world: None,
        }
    }

    /// The component for its entities.
    pub(crate) fn mark(&self) -> Ground {
        Ground(self.owner)
    }

    /// Notes that the terrain spawned, despawned or changed entities, or
    /// freed what they show.
    pub(crate) fn changed(&mut self, world: &mut World) {
        self.version += 1;
        if world.get_resource::<GroundVersions>().is_none() {
            world.insert_resource(GroundVersions::default());
        }
        let GroundVersions(versions) = world.resource_mut::<GroundVersions>();
        match versions.iter_mut().find(|(owner, _)| *owner == self.owner) {
            Some((_, version)) => *version = self.version,
            None => versions.push((self.owner, self.version)),
        }
    }

    /// Whether its entities are gone, their ids perhaps given to others: a
    /// load replaced the world's, or a rollback went back to before the last
    /// change. The terrain then forgets them all; what a rollback left of
    /// them is despawned here.
    pub(crate) fn replaced(&mut self, world: &mut World) -> bool {
        let loaded = crate::reflect::entities_replaced(world, &mut self.world);
        let known = world.get_resource::<GroundVersions>().and_then(|v| {
            let mine = v.0.iter().find(|(owner, _)| *owner == self.owner)?;
            Some(mine.1)
        });
        let rolled_back = known.unwrap_or(0) != self.version;
        if !loaded && !rolled_back {
            return false;
        }
        let left: Vec<Entity> = world
            .query::<(Entity, &Ground)>()
            .include_disabled()
            .iter()
            .filter(|(_, ground)| **ground == self.mark())
            .map(|(e, _)| e)
            .collect();
        for e in left {
            world.despawn(e);
        }
        self.changed(world);
        true
    }
}

pub(crate) fn spawn(
    world: &mut World,
    owned: &mut Owned,
    at: Transform3D,
    mesh: Mesh,
    layers: RenderLayers,
    shadows: bool,
) -> Entity {
    let look = (at, Model::new(mesh), layers, NotSaved, owned.mark());
    let entity = if shadows {
        world.spawn_derived(look)
    } else {
        let (at, model, layers, not_saved, mark) = look;
        world.spawn_derived((at, model, layers, not_saved, mark, ShadowMesh(None)))
    };
    owned.changed(world);
    entity
}
