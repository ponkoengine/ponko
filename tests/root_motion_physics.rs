//! Clips that move a walking character (features `physics3d` and `navmesh`).
#![cfg(all(feature = "physics3d", feature = "navmesh"))]

use ponko::anim::{
    AnimationClip, AnimationGraph, AnimationState, AnimationTrack, Animator, Interpolation, JointAnimation, Motion,
    Skeleton, SkeletonJoint, StateId,
};
use ponko::d3::{Character, Collider, NavAgent, NavMesh, RigidBody, Transform};
use ponko::nav::{NavBakeSettings, NavSource};
use ponko::prelude::*;
use ponko::render::MeshData;

/// A figure whose clip takes it `speed` meters forward (-z) every second.
fn walker(speed: f32) -> (Skeleton, Animator) {
    let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
    let way = vec![Vec4::ZERO, Vec4::new(0.0, 0.0, -speed, 0.0)];
    let track = AnimationTrack::new(vec![0.0, 1.0], way, Interpolation::Linear);
    let clip = AnimationClip::new(
        "walk",
        &skeleton,
        vec![JointAnimation::new(0, "root").with_translation(track)],
    );
    let states = vec![AnimationState::new(Motion::Clip(clip))];
    let graph = AnimationGraph::new(vec![], states, vec![], StateId(0)).unwrap();
    let mut animator = Animator::new(graph);
    animator.apply_root_motion = true;
    (skeleton, animator)
}

fn block(ctx: &mut Ctx, size: Vec3, at: Vec3) {
    ctx.world
        .spawn((Transform::at(at), RigidBody::fixed(), Collider::cuboid(size)));
}

/// Two seconds of a character on a floor at frames a second of `fps`, its
/// clip going at `speed`: where it is at the end.
fn run(fps: f64, speed: f32, setup: fn(&mut Ctx), start: Vec3) -> Transform {
    go(fps, speed, 0.0, setup, start)
}

/// The same with its velocity at `walk` as well.
fn go(fps: f64, speed: f32, walk: f32, setup: fn(&mut Ctx), start: Vec3) -> Transform {
    let mut world = Game::new("root motion", 1, 1)
        .physics3d(vec3(0.0, -10.0, 0.0))
        .headless_frames(true)
        .headless_frame_rate(fps)
        .sim_system(move |ctx: &mut Ctx| {
            ctx.world.query::<&mut Character>().for_each(|c| c.velocity.z = -walk);
        })
        .run_headless_with(100, move |ctx| {
            setup(ctx);
            let (skeleton, animator) = walker(speed);
            ctx.world
                .spawn((Transform::at(start), Character::new(1.8, 0.3), skeleton, animator));
        });
    world
        .query::<(&Transform, &Character)>()
        .iter()
        .next()
        .map(|(t, _)| *t)
        .unwrap()
}

fn floor(ctx: &mut Ctx) {
    block(ctx, vec3(40.0, 1.0, 40.0), vec3(0.0, -0.5, 0.0));
}

#[test]
fn a_wall_stops_a_lunge() {
    let wall = |ctx: &mut Ctx| {
        floor(ctx);
        block(ctx, vec3(10.0, 4.0, 0.2), vec3(0.0, 2.0, -1.0));
    };
    for fps in [30.0, 60.0, 144.0] {
        let z = run(fps, 2.0, wall, Vec3::ZERO).position.z;
        assert!((-0.6..-0.5).contains(&z), "{fps} frames a second: {z}");
    }
}

#[test]
fn the_way_is_as_long_at_every_frame_rate() {
    for fps in [30.0, 60.0, 144.0] {
        let z = run(fps, 2.0, floor, Vec3::ZERO).position.z;
        // Two seconds, but for the last frame, which is still to be walked.
        assert!((-4.0..-3.85).contains(&z), "{fps} frames a second: {z}");
    }
}

#[test]
fn a_fall_is_as_fast_with_a_clip() {
    let nothing = |_: &mut Ctx| {};
    let still = run(144.0, 0.0, nothing, Vec3::ZERO).position.y;
    for fps in [30.0, 144.0] {
        let y = run(fps, 2.0, nothing, Vec3::ZERO).position.y;
        assert!((y - still).abs() < 0.01, "{fps} frames a second: {y}, not {still}");
    }
}

#[test]
fn a_lunge_climbs_stairs() {
    let stairs = |ctx: &mut Ctx| {
        floor(ctx);
        for i in 1..=8 {
            let high = i as f32 * 0.2;
            block(ctx, vec3(4.0, high, 0.3), vec3(0.0, high / 2.0, -0.5 - i as f32 * 0.3));
        }
    };
    let played = run(60.0, 1.2, stairs, Vec3::ZERO).position;
    let walked = go(60.0, 0.0, 1.2, stairs, Vec3::ZERO).position;
    assert!(walked.y > 0.5, "it can climb them: {walked}");
    assert!(played.distance(walked) < 0.1, "{played}, not {walked}");
}

/// An agent on its way goes at its own speed; its clip plays on the spot.
#[test]
fn an_agent_on_its_way_is_not_moved_by_its_clip() {
    let run = |speed: f32, destination: Option<Vec3>| {
        let mut world = Game::new("root motion", 1, 1)
            .headless_frames(true)
            .run_headless_with(60, move |ctx| {
                let ground = NavSource::from_mesh(&MeshData::plane(20.0), Transform::default());
                let mesh = NavMesh::bake(&[ground], NavBakeSettings::default());
                ctx.world.insert_resource(mesh.unwrap());
                let (skeleton, animator) = walker(speed);
                let agent = NavAgent {
                    destination,
                    ..Default::default()
                };
                ctx.world.spawn((Transform::at(Vec3::ZERO), agent, skeleton, animator));
            });
        world
            .query::<(&Transform, &NavAgent)>()
            .iter()
            .next()
            .map(|(t, _)| t.position)
            .unwrap()
    };
    let there = Some(vec3(8.0, 0.0, 0.0));
    assert!(run(2.0, there).distance(run(0.0, there)) < 1e-4);
    assert!(run(2.0, None).z < -1.5, "one that stands still does what its clip does");
}
