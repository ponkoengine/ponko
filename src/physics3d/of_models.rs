//! The colliders of models whose `import.json` gives them one
//! (`"collider": "hull"`): an entity that shows such a model and has no
//! collider of its own gets it, before the step that would miss it.

use glam::Vec3;
use ponko_ecs::{Changed, Component, Entity, Or, Tick, With, Without};

use super::{Character3D, Collider3D, CollisionMeshOptions, TerrainCollider};
use crate::ctx::Ctx;
use crate::import::Shape;
use crate::three::{GltfRoot, Mesh, Model};

/// On a collider that came from the model's settings.
#[derive(Component, Clone, Copy)]
struct FromModel;

/// What was found out so far.
#[derive(Default)]
pub(crate) struct ModelColliders {
    /// By what is said of the files the meshes are of.
    by_mesh: std::collections::HashMap<Mesh, Option<Collider3D>>,
    since: Option<Tick>,
    world_loads: u64,
    /// The models of this tick, whether each has one of ours: kept from
    /// tick to tick, as a model that moves by its mesh (water) is in it
    /// every time.
    changed: Vec<(Entity, Option<Mesh>, bool)>,
}

impl ModelColliders {
    /// Looks at every model again: what is said of them changed.
    pub(crate) fn forget(&mut self) {
        self.by_mesh.clear();
        self.since = None;
    }
}

/// Gives the models that are new since the last tick the colliders their
/// settings name.
pub(crate) fn solid_models(ctx: &mut Ctx) {
    // Nothing moves bodies in this game.
    if ctx.world.get_resource::<super::Drawn3D>().is_none() {
        return;
    }
    let mut known = std::mem::take(&mut ctx.physics3d.models);
    let loads = crate::reflect::world_loads(&ctx.world);
    if known.world_loads != loads {
        known.world_loads = loads;
        known.since = None;
    }
    let world = &mut ctx.world;
    world.track_changes::<Model>();
    world.track_changes::<GltfRoot>();
    let since = known.since.filter(|&t| t >= world.history_start());
    let mut changed = std::mem::take(&mut known.changed);
    let look = |e, model: Option<&Model>, ours: Option<&FromModel>| (e, model.map(|m| m.mesh), ours.is_some());
    let mut query = world
        .query::<(Entity, Option<&Model>, Option<&FromModel>)>()
        .filter::<Or<(With<Model>, With<GltfRoot>)>>()
        .filter::<Or<(Without<Collider3D>, With<FromModel>)>>()
        .filter::<(Without<Character3D>, Without<TerrainCollider>)>()
        .include_disabled();
    match since {
        Some(since) => query
            .filter::<Or<(Changed<Model>, Changed<GltfRoot>)>>()
            .since(since)
            .for_each(|(e, model, ours)| changed.push(look(e, model, ours))),
        None => query.for_each(|(e, model, ours)| changed.push(look(e, model, ours))),
    }
    for (e, mesh, ours) in changed.drain(..) {
        let collider = match mesh {
            Some(mesh) => *known.by_mesh.entry(mesh).or_insert_with(|| {
                let path = ctx.gfx.mesh_names.name(mesh.id)?.to_string();
                ctx.collider_said_of(&path)
            }),
            None => {
                let path = ctx.world.get::<GltfRoot>(e).map(|root| root.path.clone());
                path.and_then(|path| ctx.collider_said_of(&path))
            }
        };
        match collider {
            Some(collider) => {
                ctx.world.insert(e, collider);
                ctx.world.insert(e, FromModel);
            }
            None if ours => {
                ctx.world.remove::<Collider3D>(e);
                ctx.world.remove::<FromModel>(e);
            }
            None => {}
        }
    }
    known.changed = changed;
    known.since = Some(ctx.world.advance_change_tick());
    ctx.physics3d.models = known;
}

/// The models without a collider whose settings name one: where no tick
/// runs, as in a level in the editor, nothing gives it to them.
pub(crate) fn wanted(ctx: &mut Ctx) -> Vec<(crate::d3::Transform, Collider3D)> {
    let mut models = Vec::new();
    ctx.world
        .query::<(&crate::d3::Transform, &Model)>()
        .filter::<(Without<Collider3D>, Without<Character3D>, Without<TerrainCollider>)>()
        .for_each(|(t, model)| models.push((*t, model.mesh)));
    let mut known = std::mem::take(&mut ctx.physics3d.models);
    let mut wanted = Vec::new();
    for (t, mesh) in models {
        let collider = *known.by_mesh.entry(mesh).or_insert_with(|| {
            let path = ctx.gfx.mesh_names.name(mesh.id)?.to_string();
            ctx.collider_said_of(&path)
        });
        wanted.extend(collider.map(|c| (t, c)));
    }
    ctx.physics3d.models = known;
    wanted
}

/// A capsule around the lowest twentieth of what is `tall` from `low` up, as
/// high as all of it.
fn trunk(points: &[Vec3], low: Vec3, tall: f32) -> Collider3D {
    let foot = points.iter().copied().filter(|p| p.y <= low.y + tall * 0.05);
    let (from, to) = foot.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(from, to), p| {
        (from.min(p), to.max(p))
    });
    let (middle, wide) = ((from + to) * 0.5, to - from);
    let radius = (wide.x.max(wide.z) * 0.5).max(tall * 0.01);
    Collider3D::capsule(tall.max(radius * 2.0), radius).offset(middle.with_y(low.y + tall * 0.5))
}

impl Ctx {
    /// The collider the settings of the model `path` give it, if any. What
    /// is wrong with the file was said as it was loaded.
    pub(crate) fn collider_said_of(&mut self, path: &str) -> Option<Collider3D> {
        let shape = self.gfx.model_settings(path).ok()?.collider?;
        let options = CollisionMeshOptions::default();
        let mesh = match shape {
            Shape::Hull => self.try_load_collision_mesh_with(path, options.with_convex(true)),
            Shape::Mesh => self.try_load_collision_mesh_with(path, options),
            Shape::Box | Shape::Capsule | Shape::Cylinder | Shape::Trunk => {
                let (data, ..) = self.gfx.read_solid_data(path).ok()?;
                let low = data.positions.iter().copied().reduce(Vec3::min)?;
                let high = data.positions.iter().copied().reduce(Vec3::max)?;
                let size = high - low;
                if shape == Shape::Trunk {
                    return Some(trunk(&data.positions, low, size.y));
                }
                let radius = size.x.max(size.z) * 0.5;
                let collider = match shape {
                    Shape::Box => Collider3D::cuboid(size),
                    Shape::Cylinder => Collider3D::cylinder(size.y, radius),
                    _ => Collider3D::capsule(size.y, radius),
                };
                return Some(collider.offset((low + high) * 0.5));
            }
        };
        match mesh {
            Ok(mesh) => Some(Collider3D::mesh(mesh)),
            Err(e) => {
                ponko_base::say!(Warn in path, "warning: {path} gets no collider: {e}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trunk_is_as_wide_as_the_tree_is_at_the_ground() {
        // A trunk of 0.5 m beside the middle, and leaves of 3 m over it.
        let square = |y: f32, half: f32| {
            [(-half, -half), (half, -half), (half, half), (-half, half)].map(|(x, z)| Vec3::new(x + 1.0, y, z))
        };
        let points = [square(0.0, 0.25), square(1.0, 0.25), square(1.0, 1.5), square(5.0, 0.0)].concat();
        let collider = trunk(&points, Vec3::new(-0.5, 0.0, -1.5), 5.0);
        assert_eq!(
            collider,
            Collider3D::capsule(5.0, 0.25).offset(Vec3::new(1.0, 2.5, 0.0))
        );
    }
}
