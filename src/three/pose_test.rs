//! Poses that are worked out late, or never: what reads one gets what it
//! would have got at once, and no frame shows that some were left out.

use std::sync::Arc;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use ponko_ecs::{Entity, World};

use super::collect::{Frame3D, MAX_CASCADES, capsule_crosses, frustum_planes, sphere_visible};
use super::pose::Viewers;
use super::skin::{AttachToJoint, MeshSkin, Skeleton, SkeletonJoint, SkinFrame};
use super::{
    AnimationClip, AnimationTrack, Assets3D, Camera3D, Interpolation, JointAnimation, Lighting, Mesh, MeshData, Model,
    PointLight3D, Transform3D,
};
use crate::anim::{
    AnimationEvent, AnimationGraph, AnimationLayer, AnimationParameter, AnimationState, Animator, JointMask,
    LayerBlend, Motion, MotionChild, ParamId, StateId,
};

struct Rng(u64);
impl Rng {
    /// From -1 to 1.
    fn signed(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f32 / (1u64 << 30) as f32 - 1.0
    }
    fn vec(&mut self, size: f32) -> Vec3 {
        Vec3::new(self.signed(), self.signed(), self.signed()) * size
    }
    fn turn(&mut self) -> Quat {
        Quat::from_scaled_axis(self.vec(2.5))
    }
}

/// A body: hip, chest, two arms of two joints each.
fn body() -> Skeleton {
    let at = |p: Vec3| Transform3D::at(p);
    Skeleton::new(vec![
        SkeletonJoint::new("hip", None).with_rest(at(Vec3::Y)),
        SkeletonJoint::new("chest", 0).with_rest(at(Vec3::Y * 0.5)),
        SkeletonJoint::new("arm.l", 1).with_rest(at(Vec3::X * 0.3)),
        SkeletonJoint::new("hand.l", 2).with_rest(at(Vec3::X * 0.6)),
        SkeletonJoint::new("arm.r", 1).with_rest(at(Vec3::X * -0.3)),
        SkeletonJoint::new("hand.r", 4).with_rest(at(Vec3::X * -0.6)),
    ])
}

/// A clip that throws the limbs about, on splines too.
fn wild(rng: &mut Rng, s: &Skeleton, moved: f32) -> AnimationClip {
    let times = vec![0.0, 0.4, 1.0];
    let tracks = s.joints().iter().enumerate().map(|(i, j)| {
        let turns = (0..3).map(|_| Vec4::from_array(rng.turn().to_array())).collect();
        let near = j.rest.position;
        let keys: Vec<Vec4> = (0..3).map(|_| (near + rng.vec(moved)).extend(0.0)).collect();
        let (values, how) = if i % 2 == 0 {
            (keys, Interpolation::Linear)
        } else {
            // Tangent, value, tangent.
            let bent = |k: &Vec4, rng: &mut Rng| [rng.vec(3.0).extend(0.0), *k, rng.vec(3.0).extend(0.0)];
            let values = keys.iter().flat_map(|k| bent(k, rng)).collect();
            (values, Interpolation::CubicSpline)
        };
        let sizes = (0..3).map(|_| (Vec3::ONE + rng.vec(0.3)).extend(0.0)).collect();
        JointAnimation::new(i, j.name.clone())
            .with_translation(AnimationTrack::new(times.clone(), values, how))
            .with_rotation(AnimationTrack::new(times.clone(), turns, Interpolation::Linear))
            .with_scale(AnimationTrack::new(times.clone(), sizes, Interpolation::Linear))
    });
    let tracks = tracks.collect();
    AnimationClip::new("wild", s, tracks)
}

/// Blends two clips; its other state plays a third. Both report a step.
fn graph(rng: &mut Rng, s: &Skeleton, moved: f32) -> Arc<AnimationGraph> {
    let mut clip = || Motion::Clip(wild(rng, s, moved));
    let blend = Motion::blend_1d(
        ParamId(0),
        vec![(0.0, MotionChild::new(clip())), (1.0, MotionChild::new(clip()))],
    );
    let states = [blend, clip()].map(|m| AnimationState::new(m).with_event(AnimationEvent::new(0.1, "step")));
    let speed = AnimationParameter::Float(0.4);
    AnimationGraph::new(vec![speed], states.into(), vec![], StateId(0)).expect("a valid graph")
}

/// Every kind of animator: plain, with layers over some or all joints, with
/// root motion.
fn animator(kind: usize, graphs: &[Arc<AnimationGraph>], s: &Skeleton) -> Animator {
    let mut a = Animator::new(graphs[kind % graphs.len()].clone());
    if !kind.is_multiple_of(3) {
        let mut layer = AnimationLayer::new(graphs[0].clone());
        layer.weight = 0.7;
        if kind % 3 == 2 {
            layer.mode = LayerBlend::Additive;
        }
        layer.mask = JointMask::descendants(s, "arm.l").filter(|_| kind.is_multiple_of(2));
        a.add_layer(layer);
    }
    a.extract_root_motion = kind % 4 == 3;
    a
}

/// Three corners a little way off each joint of the resting body.
fn corner(s: &Skeleton, i: usize) -> Vec3 {
    s.joint_matrix(i / 3).w_axis.truncate() + Vec3::splat(0.1 * (i % 3) as f32)
}

/// Mesh 0, of those corners.
fn meshes(s: &Skeleton) -> Assets3D {
    let n = s.joints().len();
    let data = MeshData {
        positions: (0..n * 3).map(|i| corner(s, i)).collect(),
        indices: (0..n as u32 * 3).collect(),
        joints: (0..n * 3).map(|i| [(i / 3) as u16, 0, 0, 0]).collect(),
        weights: vec![[1.0, 0.0, 0.0, 0.0]; n * 3],
        ..Default::default()
    };
    let inverse = (0..n).map(|j| s.joint_matrix(j).inverse()).collect();
    let skin = MeshSkin::new(s.shared_joints().clone(), (0..n as u16).collect(), inverse, &data);
    Assets3D {
        bounds: vec![data.bounds()],
        skins: vec![Some(Arc::new(skin))],
        ..Default::default()
    }
}

fn close(a: Mat4, b: Mat4) -> bool {
    a.abs_diff_eq(b, 1e-3)
}

#[test]
fn a_pose_read_late_is_the_one_read_at_once() {
    let mut rng = Rng(7);
    let s = body();
    let graphs = [graph(&mut rng, &s, 0.2), graph(&mut rng, &s, 0.2)];
    for kind in 0..12 {
        let mut pair = [(); 2].map(|()| (animator(kind, &graphs, &s), s.clone()));
        let mut told = [Vec::new(), Vec::new()];
        for step in 0..90 {
            for (k, (a, s)) in pair.iter_mut().enumerate() {
                a.set_float(ParamId(0), (step % 10) as f32 / 10.0);
                // Also while the last fade still runs.
                if step % 7 == 3 {
                    a.crossfade(StateId(step / 7 % 2), 0.3, 0.0);
                }
                a.update(1.0 / 30.0, s);
                told[k].extend(a.drain_events().map(|e| (step, e)));
                if k == 0 {
                    assert_eq!(s.pose.len(), 6); // read every frame
                }
            }
            let [(a, _), (b, _)] = &pair;
            let [a, b] = [a, b].map(|a| (a.root_motion().position, a.root_motion().rotation));
            assert_eq!(a, b, "kind {kind}, step {step}");
        }
        assert!(
            !told[0].is_empty() && told[0] == told[1],
            "kind {kind}: the same events"
        );
        let [(_, read), (_, late)] = pair;
        assert!(late.pose.is_pending(), "nobody asked");
        // One joint alone, then all of them.
        for j in 0..6 {
            let alone = late.pose.chain_matrix(j, |_| false).expect("a joint");
            assert!(close(alone, read.joint_matrix(j)), "kind {kind}, joint {j}");
        }
        assert!(late.pose.is_pending(), "a joint alone doesn't work out the others");
        assert_eq!(read.pose, late.pose, "kind {kind}");
    }
}

#[test]
fn a_frame_draws_the_same_when_unseen_characters_are_left_unposed() {
    let mut rng = Rng(11);
    let s = body();
    let assets = meshes(&s);
    let graphs = [
        graph(&mut rng, &s, 0.1),
        graph(&mut rng, &s, 0.1),
        graph(&mut rng, &s, 3.0), // reaches far from where it stands
    ];
    let model = Model::new(Mesh { id: 0 });
    // Twins: all of the first are posed, of the second only who is seen.
    let mut worlds = [World::new(), World::new()];
    let mut people: Vec<Entity> = Vec::new();
    for i in 0..240 {
        let mut at = Transform3D::at(rng.vec(1.0) * Vec3::new(60.0, 4.0, 60.0));
        at.rotation = rng.turn();
        at.scale = Vec3::ONE + rng.vec(0.5);
        let mount = (i % 5 == 4).then(|| AttachToJoint::new(people[rng.0 as usize % people.len()], 3));
        for (k, world) in worlds.iter_mut().enumerate() {
            let e = world.spawn((at, model, s.clone(), animator(i, &graphs, &s)));
            if let Some(mount) = mount {
                world.insert(e, mount);
            }
            if k == 0 {
                people.push(e);
            } else {
                assert_eq!(people[i], e, "twins");
            }
        }
    }
    let lamp = PointLight3D {
        shadows: true,
        range: 9.0,
        ..Default::default()
    };
    let lamps = worlds.each_mut().map(|w| w.spawn((Transform3D::at(Vec3::ZERO), lamp)));
    let mut skins = [SkinFrame::default(), SkinFrame::default()];
    let (mut unposed, mut drawn, mut shadows, mut shadows_only, mut extra) = (0, 0, 0, 0, 0);
    let people_shape = body();
    for step in 0..60 {
        let mut camera = Camera3D::new(Vec2::new(1280.0, 720.0));
        camera.position = rng.vec(40.0) * Vec3::new(1.0, 0.3, 1.0) + Vec3::Y * 8.0;
        camera.look_at(rng.vec(30.0) * Vec3::new(1.0, 0.1, 1.0));
        camera.far = 60.0;
        let mut lighting = literal!(Lighting {
            shadows: step % 4 != 0,
            shadow_distance: 30.0,
            shadow_refresh: 1,
            ..Default::default()
        });
        lighting.sun_direction = Vec3::new(rng.signed(), -0.4, rng.signed());
        let lit_from = rng.vec(20.0);
        let frames = [0, 1].map(|k| {
            let (world, skins) = (&mut worlds[k], &mut skins[k]);
            world.get_mut::<Transform3D>(lamps[k]).unwrap().position = lit_from;
            let animated = |(a, s): (&mut Animator, &mut Skeleton)| a.update(0.05, s);
            world.query::<(&mut Animator, &mut Skeleton)>().for_each(animated);
            if k == 1 {
                skins.viewers.clear();
                skins.viewers.add_camera(&camera);
                if lighting.shadows {
                    skins.viewers.add_shadows(&camera, &lighting);
                    skins.viewers.add_lamps(world);
                }
            }
            super::joints::pose_skeletons(world, skins, &assets);
            skins.collect(world, &assets);
            let mut frame = Frame3D::default();
            frame.collect(world, &assets, skins, &camera, &lighting);
            frame
        });
        // Each character drawn, per view, where and in which pose.
        let shown = [0, 1].map(|k| {
            let (frame, skins) = (&frames[k], &skins[k]);
            let views = std::iter::once(&frame.runs).chain(&frame.shadow_runs);
            let mut shown = Vec::new();
            for (view, runs) in views.enumerate() {
                for &(mesh, ..) in runs {
                    // Mesh ids past the real one are the skinned draws.
                    let draw = &skins.draws[mesh as usize - 1];
                    let first = draw.first as usize;
                    let pose = &skins.matrices[first..first + 6];
                    shown.push((view, draw.entity, draw.instance.model, pose.to_vec()));
                }
            }
            shown.sort_by_key(|s| (s.0, s.1));
            shown
        });
        // The renderer culls by a loose box around the pose, so it may draw
        // somebody more, but nobody of whom a triangle is in the picture.
        let (planes, near) = (frustum_planes(camera.view_proj()), camera.near * 2.0);
        let lit = Camera3D {
            far: lighting.shadow_distance.max(near),
            ..camera
        };
        let lit = frustum_planes(lit.view_proj());
        let in_picture = |view: usize, corners: &[Vec3]| {
            let radius = corners.iter().fold(0.0f32, |r, c| r.max(c.distance(corners[0])));
            match view {
                0 => sphere_visible(&planes, corners[0], radius),
                1..=MAX_CASCADES => {
                    let end = corners[0] + lighting.sun_direction.normalize() * 60.0;
                    capsule_crosses(&lit, corners[0], end, radius)
                }
                // A lamp whose light is out of the picture shows no shadow.
                _ => {
                    sphere_visible(&planes, lit_from, lamp.range) && corners[0].distance(lit_from) < lamp.range + radius
                }
            }
        };
        let mut posed = shown[1].iter().peekable();
        for s in &shown[0] {
            if posed.next_if(|p| *p == s).is_some() {
                continue;
            }
            extra += 1;
            for (joint, matrix) in s.3.iter().enumerate() {
                let at = Mat4::from_cols_array_2d(&s.2) * *matrix;
                let corners = [0, 1, 2].map(|c| at.transform_point3(corner(&people_shape, joint * 3 + c)));
                assert!(!in_picture(s.0, &corners), "step {step}: view {} lacks {}", s.0, s.1);
            }
        }
        assert!(posed.next().is_none(), "step {step}: somebody more is drawn");
        assert_eq!(skins[0].unposed, 0);
        unposed += skins[1].unposed;
        let seen = shown[0].iter().filter(|s| s.0 == 0).count();
        drawn += seen;
        shadows += shown[0].len() - seen;
        let on_camera = |e: u64| shown[0].iter().any(|s| s.0 == 0 && s.1 == e);
        shadows_only += shown[0].iter().filter(|s| s.0 > 0 && !on_camera(s.1)).count();
    }
    assert!(extra * 50 < drawn + shadows, "{extra} drawn for nothing");
    assert!(drawn > 500 && shadows > 500, "{drawn} drawn, {shadows} shadows");
    assert!(shadows_only > 50, "{shadows_only} shadows of characters out of view");
    assert!(unposed > 240 * 60 / 4, "{unposed} of {} left unposed", 240 * 60);
    // Whoever asks afterwards finds everybody in the same pose.
    let [first, second] = &worlds;
    for &e in &people {
        let pose = |w: &World| w.get::<Skeleton>(e).unwrap().pose.clone();
        assert_eq!(pose(first), pose(second));
        assert_eq!(first.get::<Transform3D>(e), second.get::<Transform3D>(e), "riders too");
    }
}

#[test]
fn without_a_list_of_viewers_everything_is_posed() {
    let mut viewers = Viewers::default();
    assert!(viewers.see(Vec3::splat(1e6), 0.1));
    viewers.clear();
    assert!(!viewers.see(Vec3::splat(1e6), 0.1), "nobody is there");
    assert!(viewers.see(Vec3::ZERO, f32::INFINITY), "a reach nobody knows");
    assert!(viewers.see(Vec3::ZERO, f32::NAN));
}
