//! What teams remember of a building they no longer see: [`Remembered`].

use glam::Vec2;
use ponko_ecs::{Component, Entity, Without, World};

use super::{FogOfWar, RememberedInFog, Team};
use crate::camera::RenderLayers;
use crate::ecs::{Sprite, Transform2D};
use crate::hierarchy::{Hidden, WorldHierarchy as _};

/// A sprite or model of a [`RememberedInFog`] entity as it was when a team
/// lost sight of it. The engine makes these entities, and despawns them when
/// the team looks there again; the picture has those of its own team.
///
/// They hold a transform and what is drawn, nothing else. They are part of the
/// simulation, so a query of the game for every sprite finds them too: leave
/// them out with `Without<Remembered>`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
pub struct Remembered {
    /// The entity it is the memory of, dead or alive.
    pub of: Entity,
    /// Those who remember, a bit for each team.
    pub teams: u32,
    /// Where the entity's middle was, from the map's origin.
    pub(super) at: Vec2,
    /// How far it reached from there.
    pub(super) radius: f32,
}

/// Copies the components `$c` that `$from` has to `$to`.
macro_rules! copy_all {
    ($world:ident, $from:expr => $to:expr, $($c:ty),+ $(,)?) => {
        $(if let Some(c) = $world.get::<$c>($from).cloned() {
            $world.insert($to, c);
        })+
    };
}

/// A copy of what is drawn of `e` itself.
fn copy(world: &mut World, e: Entity, memory: Remembered) {
    if world.has::<Hidden>(e) {
        return;
    }
    if world.has::<Sprite>(e)
        && let Some(&t) = world.get::<Transform2D>(e)
    {
        let made = world.spawn((t, memory));
        copy_all!(
            world, e => made,
            Sprite,
            RenderLayers,
            crate::sprite_slice::SpriteSlice,
            crate::sprite_material::BlendMode,
            crate::sprite_material::SpriteMaterial,
        );
    }
    #[cfg(feature = "3d")]
    {
        use crate::render::{Model, ModelMaterial, ModelMaterials, ShadowMesh};
        let drawn = world.has::<Model>(e) || world.has::<crate::render::LodGroup>(e);
        let skinned = world.has::<crate::anim::SkinOf>(e) || world.has::<crate::anim::Skeleton>(e);
        if drawn
            && !skinned
            && let Some(&t) = world.get::<crate::d3::Transform>(e)
        {
            let made = world.spawn((t, memory));
            copy_all!(
                world, e => made,
                Model,
                crate::render::LodGroup,
                ModelMaterial,
                ModelMaterials,
                ShadowMesh,
                RenderLayers,
            );
        }
    }
}

impl FogOfWar {
    /// Keeps what teams lost sight of in this step, and drops what they see
    /// again.
    pub(super) fn remember(&mut self, world: &mut World) {
        let mut gone = Vec::new();
        world.query::<(Entity, &mut Remembered)>().for_each(|(e, memory)| {
            let still = memory.teams & !self.now_around(self.origin + memory.at, memory.radius);
            if still == 0 {
                gone.push(e);
            } else if still != memory.teams {
                memory.teams = still;
            }
        });
        for e in gone {
            world.despawn(e);
        }
        let mut lost: Vec<(Entity, Remembered)> = Vec::new();
        let mut look = |e: Entity, at: Vec2, building: &mut RememberedInFog, team: Option<&Team>| {
            let sees = self.now_around(at, building.radius) | team.map_or(0, |t| t.bit());
            if sees == building.seen_by {
                return;
            }
            let teams = building.seen_by & !sees;
            building.seen_by = sees;
            if teams != 0 {
                let memory = Remembered {
                    of: e,
                    teams,
                    at: at - self.origin,
                    radius: building.radius,
                };
                lost.push((e, memory));
            }
        };
        if self.on_ground {
            #[cfg(feature = "3d")]
            world
                .query::<(Entity, &crate::d3::Transform, &mut RememberedInFog, Option<&Team>)>()
                .filter::<Without<Remembered>>()
                .for_each(|(e, t, building, team)| look(e, super::FogPlace::flat(t.position), building, team));
        } else {
            world
                .query::<(Entity, &Transform2D, &mut RememberedInFog, Option<&Team>)>()
                .filter::<Without<Remembered>>()
                .for_each(|(e, t, building, team)| look(e, t.position, building, team));
        }
        for (e, memory) in lost {
            let parts: Vec<Entity> = std::iter::once(e).chain(world.descendants(e)).collect();
            for part in parts {
                copy(world, part, memory);
            }
        }
    }
}
