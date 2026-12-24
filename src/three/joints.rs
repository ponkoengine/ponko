//! What hangs from the joints of skeletons ([`AttachToJoint`]): a sword in a
//! hand, a lamp on a robot's arm. It moves here, before the renderer lists
//! the models it draws.

use glam::{Mat4, Vec3};
use ponko_ecs::{Entity, Or, With, Without, World};

use super::{Assets3D, SkinFrame, Transform3D};
use crate::anim::{AttachToJoint, Skeleton};
use crate::attach::Attached3D;

/// Reused by [`pose_skeletons`], so a frame allocates nothing.
#[derive(Default)]
struct Scratch {
    /// What hangs from joints, and how many attachments up its skeleton's own
    /// place is settled.
    attached: Vec<(usize, Entity, AttachToJoint)>,
    /// The children of what hangs from joints.
    carried: Vec<Entity>,
    /// Whether attachments that hang from each other were reported.
    warned_loop: bool,
}

/// Works out the joints of every skeleton that somebody can see (see
/// [`SkinFrame::viewers`]) and moves what is attached to joints.
pub(crate) fn pose_skeletons(world: &mut World, skins: &mut SkinFrame, assets: &Assets3D) {
    crate::profile_scope!("render/collect/skins/pose");
    // What hangs from something has its place only after `attach`; that works
    // out the joints it needs by itself.
    type Free = (Without<AttachToJoint>, Without<Attached3D>);
    type Hanging = Or<(With<AttachToJoint>, With<Attached3D>)>;
    skins.list_worn(world, assets);
    skins.unposed = skins.pose_seen::<Free>(world, assets);
    attach_all(world);
    skins.unposed += skins.pose_seen::<Hanging>(world, assets);
}

fn attach_all(world: &mut World) {
    if world.query::<&AttachToJoint>().count() == 0 {
        return;
    }
    let mut scratch = world
        .get_resource_mut::<Scratch>()
        .map(std::mem::take)
        .unwrap_or_default();
    attach(world, &mut scratch);
    match world.get_resource_mut::<Scratch>() {
        Some(kept) => *kept = scratch,
        None => world.insert_resource(scratch),
    }
}

/// Moves what is attached to joints: first what hangs from a skeleton that
/// is attached to nothing, then what hangs from those, and so on, so a
/// whole chain is in this frame's place. Children of what moved
/// ([`Attached3D`]) go with it, also where a chain goes on from one.
fn attach(world: &mut World, scratch: &mut Scratch) {
    let Scratch {
        attached,
        carried,
        warned_loop,
    } = scratch;
    attached.clear();
    world
        .query::<(Entity, &AttachToJoint)>()
        .for_each(|(e, a)| attached.push((0, e, *a)));
    // No chain without a loop has more links than this.
    let most = attached.len() + world.len();
    let mut looped = None;
    attached.retain_mut(|(depth, e, a)| {
        let (mut up, mut links) = (a.skeleton, 0);
        loop {
            up = if let Some(next) = world.get::<AttachToJoint>(up) {
                *depth += 1;
                next.skeleton
            } else if let Some(next) = world.get::<Attached3D>(up) {
                next.to
            } else {
                return true;
            };
            links += 1;
            if links > most {
                looped = Some(*e);
                return false;
            }
        }
    });
    if let Some(e) = looped
        && !std::mem::replace(warned_loop, true)
    {
        ponko_base::say!(
            Warn,
            "entity {e:?} is attached to a joint of something that is attached to it in turn \
             (AttachToJoint): what hangs in such a loop stays where it is"
        );
    }
    if attached.iter().any(|(depth, ..)| *depth > 0) {
        attached.sort_unstable_by_key(|(depth, ..)| *depth);
    }
    for (_, e, a) in &*attached {
        let (Some(s), Some(t)) = (world.get::<Skeleton>(a.skeleton), world.get::<Transform3D>(a.skeleton)) else {
            continue;
        };
        let Some(joint) = s.drawn_matrix(a.joint) else {
            continue;
        };
        // On a hidden joint, or a model hidden so itself: no size (and a
        // light no light) until it shows again.
        let hidden = joint == Mat4::ZERO || t.scale == Vec3::ZERO;
        let at = t.matrix() * a.holder(s, joint) * a.offset.matrix();
        let Some(mine) = world.get_mut::<Transform3D>(*e) else {
            continue;
        };
        if hidden {
            mine.scale = Vec3::ZERO;
        } else {
            let (scale, rotation, position) = at.to_scale_rotation_translation();
            *mine = Transform3D {
                rotation,
                position,
                scale,
            };
        }
        crate::hierarchy::carry_children(world, *e, carried);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimatedProperty, SkeletonJoint};
    use crate::three::{MeshData, MeshSkin, Model};
    use glam::{Quat, vec3};
    use std::sync::Arc;

    fn pose(world: &mut World) {
        pose_skeletons(world, &mut SkinFrame::default(), &Assets3D::default());
    }

    fn arm() -> Skeleton {
        Skeleton::new(vec![
            SkeletonJoint::new("root", None),
            SkeletonJoint::new("tip", 0).with_rest(Transform3D::at(vec3(0.0, 1.0, 0.0))),
        ])
    }

    /// An assets table with mesh 0: a two-corner "stick" skinned to `arm`
    /// (one corner on each joint).
    fn stick(s: &Skeleton) -> Assets3D {
        let data = MeshData {
            positions: vec![Vec3::ZERO, vec3(0.0, 1.0, 0.0), Vec3::ZERO],
            indices: vec![0, 1, 2],
            joints: vec![[0, 0, 0, 0], [1, 0, 0, 0], [0, 0, 0, 0]],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            ..Default::default()
        };
        let inverse = (0..2).map(|j| s.joint_matrix(j).inverse()).collect();
        let skin = MeshSkin::new(s.shared_joints().clone(), vec![0, 1], inverse, &data);
        Assets3D {
            bounds: vec![data.bounds()],
            skins: vec![Some(Arc::new(skin))],
            ..Default::default()
        }
    }

    #[test]
    fn what_hangs_from_a_bent_joint_turns_with_it() {
        let mut world = World::new();
        let mut s = arm();
        s.pose[0].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let body = world.spawn((Transform3D::at(vec3(10.0, 0.0, 0.0)), s));
        let cup = world.spawn((
            Transform3D::default(),
            AttachToJoint::new(body, 1).with_offset(Transform3D::at(vec3(0.0, 0.5, 0.0))),
        ));
        pose(&mut world);
        // On the bent tip, then half a unit along the tip's up (now -x).
        let at = world.get::<Transform3D>(cup).unwrap().position;
        assert!(at.abs_diff_eq(vec3(8.5, 0.0, 0.0), 1e-5), "{at}");
    }

    #[test]
    fn a_chain_of_attachments_moves_in_one_frame_whatever_the_spawn_order() {
        for backwards in [false, true] {
            let mut world = World::new();
            let spawn = |world: &mut World| world.spawn((Transform3D::default(), arm()));
            let (horse, rider, lance) = if backwards {
                let lance = spawn(&mut world);
                let rider = spawn(&mut world);
                (spawn(&mut world), rider, lance)
            } else {
                (spawn(&mut world), spawn(&mut world), spawn(&mut world))
            };
            // Inserted in either order too, so the query meets the lance first.
            let mut links = [(rider, horse), (lance, rider)];
            if backwards {
                links.reverse();
            }
            for (e, on) in links {
                world.insert(e, AttachToJoint::new(on, 1));
            }
            for x in [0.0, 5.0] {
                world.get_mut::<Transform3D>(horse).unwrap().position.x = x;
                pose(&mut world);
                assert_eq!(world.get::<Transform3D>(lance).unwrap().position, vec3(x, 2.0, 0.0));
            }
            // In a loop: no hang, and nothing moves.
            world.insert(horse, AttachToJoint::new(lance, 1));
            let before = *world.get::<Transform3D>(lance).unwrap();
            pose(&mut world);
            pose(&mut world);
            assert_eq!(*world.get::<Transform3D>(lance).unwrap(), before);
            assert!(world.get_resource::<Scratch>().unwrap().warned_loop);
        }
    }

    #[test]
    fn what_hangs_from_a_thing_on_a_joint_moves_in_the_same_frame() {
        let mut world = World::new();
        let body = world.spawn((Transform3D::default(), arm()));
        let helmet = world.spawn((Transform3D::default(), AttachToJoint::new(body, 1)));
        // Hair on the helmet, a bow in the hair, and a bird on the bow's tip.
        let up = Transform3D::at(vec3(0.0, 1.0, 0.0));
        let hair = world.spawn((Transform3D::default(), Attached3D { to: helmet, offset: up }));
        let bow = world.spawn((Transform3D::default(), arm(), Attached3D { to: hair, offset: up }));
        let bird = world.spawn((Transform3D::default(), AttachToJoint::new(bow, 1)));
        crate::hierarchy::update(&mut world, crate::hierarchy::Mode::Tick);
        for x in [0.0, 5.0, 7.0] {
            world.get_mut::<Transform3D>(body).unwrap().position.x = x;
            pose(&mut world);
            for (e, y) in [(helmet, 1.0), (hair, 2.0), (bow, 3.0), (bird, 4.0)] {
                assert_eq!(world.get::<Transform3D>(e).unwrap().position, vec3(x, y, 0.0));
            }
        }
    }

    #[test]
    fn what_hangs_from_a_hidden_joint_is_scaled_to_nothing_in_place() {
        let mut world = World::new();
        let owner = world.spawn((Transform3D::at(vec3(2.0, 0.0, 0.0)), arm()));
        let lamp = world.spawn((Transform3D::default(), AttachToJoint::new(owner, 1)));
        let shown = world.spawn((Transform3D::default(), AttachToJoint::new(owner, 0)));
        pose(&mut world);
        assert_eq!(world.get::<Transform3D>(lamp).unwrap().scale, Vec3::ONE);
        world
            .get_mut::<Skeleton>(owner)
            .unwrap()
            .set_property(AnimatedProperty::JointVisible(1), glam::Vec4::ZERO);
        pose(&mut world);
        let t = *world.get::<Transform3D>(lamp).unwrap();
        assert_eq!(t.scale, Vec3::ZERO);
        assert_eq!(t.position, vec3(2.0, 1.0, 0.0), "it stays where it hangs");
        assert_eq!(world.get::<Transform3D>(shown).unwrap().scale, Vec3::ONE);
    }

    #[test]
    fn what_a_hand_holds_keeps_its_size_on_a_skeleton_in_centimetres() {
        let scaled = |by: f32| Transform3D {
            scale: Vec3::splat(by),
            ..Default::default()
        };
        let mut world = World::new();
        // A model in centimetres: a hand 100 units up, a root that scales by
        // 0.01, and one that also has a joint scaled back up by 100 below it.
        for (root, hand, up) in [
            (0.01, 1.0, 100.0),
            (100.0, 1.0, 0.01),
            (1.0, 1.0, 1.0),
            (1.0, 100.0, 1.0),
        ] {
            let mut s = Skeleton::new(vec![
                SkeletonJoint::new("root", None).with_rest(scaled(root)),
                SkeletonJoint::new("hand", 0).with_rest(Transform3D {
                    position: vec3(0.0, up, 0.0),
                    ..scaled(hand)
                }),
            ]);
            s.pose[1].scale *= 2.0;
            let person = world.spawn((scaled(3.0), s));
            let cup = AttachToJoint::new(person, 1).with_offset(Transform3D {
                position: vec3(0.0, 0.05, 0.0),
                ..scaled(0.1)
            });
            let held = world.spawn((Transform3D::default(), cup));
            let stretched = world.spawn((Transform3D::default(), cup.with_joint_stretch(true)));
            pose(&mut world);
            let held = *world.get::<Transform3D>(held).unwrap();
            assert!(held.position.abs_diff_eq(vec3(0.0, 3.15, 0.0), 1e-4), "{held:?}");
            assert!(held.scale.abs_diff_eq(Vec3::splat(0.3), 1e-4), "{held:?}");
            let stretched = *world.get::<Transform3D>(stretched).unwrap();
            assert!(
                stretched.position.abs_diff_eq(vec3(0.0, 3.3, 0.0), 1e-4),
                "{stretched:?}"
            );
            assert!(stretched.scale.abs_diff_eq(Vec3::splat(0.6), 1e-4), "{stretched:?}");
        }
    }

    #[test]
    fn skinning_scratch_follows_a_same_id_world_load() {
        use crate::reflect::WorldReflect;
        let mut world = World::new();
        world.reflect::<Transform3D>();
        let mut bent = arm();
        let assets = stick(&bent);
        bent.pose[0].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let mesh = crate::three::Mesh { id: 0 };
        let body = world.spawn((Transform3D::default(), Model::new(mesh), bent));
        let cup = world.spawn((Transform3D::default(), AttachToJoint::new(body, 1)));
        let mut frame = SkinFrame::default();
        pose_skeletons(&mut world, &mut frame, &assets);
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 1);
        // The next scene: the same ids, the body moved, skeletons and joint
        // attachments not saved (they aren't reflected).
        world.get_mut::<Transform3D>(body).unwrap().position = vec3(5.0, 0.0, 0.0);
        let next = world.save().unwrap();
        world.load(&next).unwrap();
        pose_skeletons(&mut world, &mut frame, &assets);
        frame.collect(&mut world, &assets);
        assert!(
            frame.draws.is_empty() && frame.matrices.is_empty(),
            "nothing of the old pose is drawn"
        );
        // The game adds an unbent skeleton to the same id.
        world.insert(body, Model::new(mesh));
        world.insert(body, arm());
        world.insert(cup, AttachToJoint::new(body, 1));
        pose_skeletons(&mut world, &mut frame, &assets);
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 1);
        assert_eq!(frame.draws[0].matrix, Transform3D::at(vec3(5.0, 0.0, 0.0)).matrix());
        let tip = frame.matrices[1].transform_point3(vec3(0.0, 1.0, 0.0));
        assert!(
            tip.abs_diff_eq(vec3(0.0, 1.0, 0.0), 1e-5),
            "the new pose, not the old one: {tip}"
        );
        let cup_at = world.get::<Transform3D>(cup).unwrap().position;
        assert!(
            cup_at.abs_diff_eq(vec3(5.0, 1.0, 0.0), 1e-5),
            "on the new skeleton's tip: {cup_at}"
        );
    }
}
