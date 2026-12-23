//! The entities a [`LargeTerrain`](super::LargeTerrain), a
//! [`Planet`](crate::planet::Planet) and a [`FarTerrain`](super::FarTerrain)
//! draw with. They belong to the terrain, which makes them from data it
//! keeps outside the world: saves leave them out, and after a load it makes
//! them again.

use ponko_ecs::{Entity, World};

use super::{Mesh, Model, ShadowMesh};
use crate::camera::RenderLayers;
use crate::d3::Transform as Transform3D;
use crate::reflect::NotSaved;

pub(crate) fn spawn(world: &mut World, at: Transform3D, mesh: Mesh, layers: RenderLayers, shadows: bool) -> Entity {
    let entity = world.spawn((at, Model::new(mesh), layers, NotSaved));
    if !shadows {
        world.insert(entity, ShadowMesh(None));
    }
    entity
}
