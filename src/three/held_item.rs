//! First-person held items ([`HeldItem`]): kept in front of the camera, with
//! what is attached to them. The [`ViewModel`] draws them.

use glam::{Quat, Vec3};
use ponko_ecs::{Component, Entity, World};

use super::{Camera3D, Transform3D, ViewModel};
use crate::camera::RenderLayers;

/// A held item: a model that stays at [`offset`](Self::offset) from the
/// eye (the main 3D camera), drawn by the [`ViewModel`] over the world.
///
/// Every frame the engine sets the entity's `Transform` to the camera's
/// times the offset: at the end of [`Phase::Animate`](crate::game::Phase::Animate),
/// right after the camera rigs placed the camera (so later systems can
/// read where it is), and again just before the 3D frame is drawn (after
/// any later camera move). With a [`ViewModel`] it also puts the entity, and
/// everything attached to it (a scope, a magazine, the parts of a glTF scene),
/// on the view model's layers. Change the offset to sway, bob or recoil it.
///
/// To put it down, remove `HeldItem` and give the entity a place: it is an
/// ordinary thing in the world again, on the [`RenderLayers`] it had before.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::HeldItem;
/// let sword = HeldItem::at(vec3(0.3, -0.25, -0.6)).rotated(Quat::from_rotation_x(0.4));
/// assert_eq!(sword.offset.position, vec3(0.3, -0.25, -0.6));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct HeldItem {
    /// Where it is, turned and scaled, in the eye's space: +X right, +Y
    /// up, -Z ahead.
    pub offset: Transform3D,
}

impl Default for HeldItem {
    fn default() -> Self {
        Self::at(Vec3::new(0.25, -0.2, -0.5))
    }
}

impl HeldItem {
    /// Held at `position` in the eye's space (+X right, +Y up, -Z ahead).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let held = ponko::d3::HeldItem::at(vec3(0.0, -0.3, -0.4));
    /// # let _ = held;
    /// ```
    #[must_use]
    pub fn at(position: Vec3) -> Self {
        Self {
            offset: Transform3D::at(position),
        }
    }

    /// The same, turned by `rotation` in the eye's space.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let held = ponko::d3::HeldItem::default().rotated(Quat::from_rotation_y(0.3));
    /// # let _ = held;
    /// ```
    #[must_use]
    pub fn rotated(mut self, rotation: Quat) -> Self {
        self.offset.rotation = rotation;
        self
    }

    /// Where `camera` puts it in the world.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Cellar", 800, 600).run_headless_with(1, |ctx| {
    ///     ctx.scene3d.camera.position = vec3(0.0, 1.7, 0.0);
    ///     ctx.scene3d.camera.rotation = Quat::IDENTITY; // looking along -Z
    ///     let at = ponko::d3::HeldItem::at(vec3(0.2, 0.0, -0.5)).placed(&ctx.scene3d.camera);
    ///     assert!(at.position.abs_diff_eq(vec3(0.2, 1.7, -0.5), 1e-6));
    /// });
    /// ```
    #[must_use]
    pub fn placed(&self, camera: &Camera3D) -> Transform3D {
        Transform3D {
            position: camera.position + camera.rotation * self.offset.position,
            rotation: camera.rotation * self.offset.rotation,
            scale: self.offset.scale,
        }
    }
}

/// On what the view model draws: the layers it had in the world, which it
/// gets back when it is put down. Saved, so that also holds after a load.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize, Component)]
pub(crate) struct HeldLayers {
    /// Its own, `None` when it had none.
    own: Option<RenderLayers>,
    /// The view model's, as they were put on it.
    given: RenderLayers,
}

/// Reused by [`place_held_items`], so a frame allocates nothing.
#[derive(Default)]
struct Scratch {
    /// What is in the hand: held items first, then all that hangs on them.
    held: Vec<Entity>,
    /// Entities whose layers may have to change.
    look: Vec<Entity>,
}

/// What `e` moves with: the entity it is attached to, or the skeleton that
/// has its joint or its skin.
fn hangs_on(world: &World, e: Entity) -> Option<Entity> {
    crate::hierarchy::WorldHierarchy::parent(world, e)
        .or_else(|| world.get::<crate::anim::AttachToJoint>(e).map(|a| a.skeleton))
        .or_else(|| world.get::<crate::anim::SkinOf>(e).map(|s| s.0))
        .filter(|&on| on != e)
}

/// Whether `e` is a [`HeldItem`] or part of one.
fn in_hand(world: &World, mut e: Entity) -> bool {
    // Links may loop until the hierarchy is next brought up to date.
    for _ in 0..64 {
        if world.has::<HeldItem>(e) {
            return true;
        }
        match hangs_on(world, e) {
            Some(on) => e = on,
            None => return false,
        }
    }
    false
}

/// Puts every [`HeldItem`] at its place in front of `camera`, with what is
/// attached to it. With a view model they are all on its layers; what isn't
/// in the hand any more gets back its own.
pub(crate) fn place_held_items(world: &mut World, camera: &Camera3D, view_model: Option<&ViewModel>) {
    let any = world.query::<&HeldItem>().count() > 0;
    if !any && world.query::<&HeldLayers>().count() == 0 {
        return;
    }
    let mut scratch = world
        .get_resource_mut::<Scratch>()
        .map(std::mem::take)
        .unwrap_or_default();
    scratch.held.clear();
    if any {
        place(world, camera, &mut scratch.held);
    }
    set_layers(world, view_model.map(|vm| vm.layers), &mut scratch);
    match world.get_resource_mut::<Scratch>() {
        Some(kept) => *kept = scratch,
        None => world.insert_resource(scratch),
    }
}

fn place(world: &mut World, camera: &Camera3D, held: &mut Vec<Entity>) {
    type Drawn = crate::hierarchy::DrawnPoses<Transform3D>;
    world
        .query::<(Entity, &HeldItem, &mut Transform3D)>()
        .for_each(|(e, item, t)| {
            *t = item.placed(camera);
            held.push(e);
        });
    if !held.iter().any(|&e| world.has::<crate::hierarchy::Children>(e)) {
        return;
    }
    // Its parts come along now, not a tick late.
    if world.get_resource::<Drawn>().is_none() {
        Drawn::install(world);
    }
    world.resource_scope::<Drawn, _>(|world, notes| {
        for &e in held.iter() {
            if let Some(&t) = world.get::<Transform3D>(e) {
                crate::hierarchy::draw_children_at(world, e, t, &mut notes.0);
            }
        }
    });
}

/// Puts `layers` on everything in the hand (`held` has the held items) and
/// gives back what was put on anything else.
fn set_layers(world: &mut World, layers: Option<RenderLayers>, scratch: &mut Scratch) {
    use crate::anim::{AttachToJoint, SkinOf};
    let Scratch { held, look } = scratch;
    look.clear();
    if layers.is_some() && !held.is_empty() {
        // Held by a joint of held arms, or drawn with their skeleton.
        world
            .query::<(Entity, &AttachToJoint)>()
            .for_each(|(e, _)| look.push(e));
        world.query::<(Entity, &SkinOf)>().for_each(|(e, _)| look.push(e));
        look.retain(|&e| in_hand(world, e));
        held.append(look);
        let (mut next, end) = (0, world.len());
        while let Some(&e) = held.get(next) {
            next += 1;
            if held.len() > end {
                break; // links that loop, despawned at the next update
            }
            held.extend(crate::hierarchy::WorldHierarchy::children(world, e));
        }
    } else {
        held.clear();
    }
    if let Some(layers) = layers {
        for &e in held.iter() {
            let (now, was) = (
                world.get::<RenderLayers>(e).copied(),
                world.get::<HeldLayers>(e).copied(),
            );
            let own = match was {
                // As it was put there, or changed by the game since.
                Some(was) if now == Some(was.given) => was.own,
                _ => now,
            };
            let mark = HeldLayers { own, given: layers };
            if now != Some(layers) {
                world.insert(e, layers);
            }
            if was != Some(mark) {
                world.insert(e, mark);
            }
        }
    }
    world.query::<(Entity, &HeldLayers)>().for_each(|(e, _)| look.push(e));
    look.retain(|&e| layers.is_none() || !in_hand(world, e));
    for e in look.drain(..) {
        let Some(mark) = world.remove::<HeldLayers>(e) else {
            continue;
        };
        if world.get::<RenderLayers>(e) != Some(&mark.given) {
            continue; // the game's own by now
        }
        match mark.own {
            Some(own) => drop(world.insert(e, own)),
            None => drop(world.remove::<RenderLayers>(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_items_follow_the_camera_and_join_the_view_model_layers() {
        let mut world = World::new();
        let held = world.spawn((HeldItem::at(Vec3::new(0.0, 0.0, -1.0)), Transform3D::default()));
        let loose = world.spawn((Transform3D::at(Vec3::X),));
        let mut camera = Camera3D::new(glam::Vec2::new(800.0, 600.0));
        camera.position = Vec3::new(1.0, 2.0, 3.0);
        camera.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2); // looking along -X
        place_held_items(&mut world, &camera, None);
        let at = world.get::<Transform3D>(held).unwrap().position;
        assert!(at.abs_diff_eq(Vec3::new(0.0, 2.0, 3.0), 1e-5), "a metre ahead: {at}");
        assert!(
            world.get::<RenderLayers>(held).is_none(),
            "no view model: layers untouched"
        );
        let vm = ViewModel::default();
        place_held_items(&mut world, &camera, Some(&vm));
        assert_eq!(world.get::<RenderLayers>(held), Some(&vm.layers));
        assert!(world.get::<RenderLayers>(loose).is_none());
    }

    #[test]
    fn a_held_item_brings_its_parts_and_gets_its_own_layers_back() {
        use crate::attach::Attached3D;
        use crate::hierarchy::WorldHierarchy;
        let mut world = World::new();
        let mine = RenderLayers::layer(3);
        let gun = world.spawn((HeldItem::default(), Transform3D::default(), mine));
        let part = |world: &mut World, to: Entity| {
            let at = Attached3D::to(to).offset(Transform3D::at(Vec3::Y));
            world.spawn((Transform3D::default(), at))
        };
        let slide = part(&mut world, gun);
        let screw = part(&mut world, slide);
        world.update_hierarchy();
        let mut camera = Camera3D::new(glam::Vec2::new(800.0, 600.0));
        camera.position = Vec3::X * 9.0;
        camera.rotation = Quat::IDENTITY;
        let vm = ViewModel::default();
        let on = |world: &World, e| world.get::<RenderLayers>(e).copied();
        for _ in 0..2 {
            place_held_items(&mut world, &camera, Some(&vm));
            for e in [gun, slide, screw] {
                assert_eq!(on(&world, e), Some(vm.layers));
            }
        }
        let at = |world: &World, e| world.get::<Transform3D>(e).unwrap().position;
        assert!(at(&world, screw).abs_diff_eq(at(&world, gun) + Vec3::Y * 2.0, 1e-5));
        // A scope that comes later; the slide comes off.
        let scope = part(&mut world, gun);
        world.remove::<Attached3D>(slide);
        world.update_hierarchy();
        place_held_items(&mut world, &camera, Some(&vm));
        assert_eq!(on(&world, scope), Some(vm.layers));
        assert_eq!([slide, screw].map(|e| on(&world, e)), [None, None]);
        // Third person for a while, back, then put down.
        place_held_items(&mut world, &camera, None);
        assert_eq!([gun, scope].map(|e| on(&world, e)), [Some(mine), None]);
        place_held_items(&mut world, &camera, Some(&vm));
        assert_eq!(on(&world, gun), Some(vm.layers));
        world.remove::<HeldItem>(gun);
        place_held_items(&mut world, &camera, Some(&vm));
        assert_eq!([gun, scope].map(|e| on(&world, e)), [Some(mine), None]);
        assert_eq!(world.query::<&HeldLayers>().count(), 0);
    }
}
