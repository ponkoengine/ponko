//! Hidden and disabled entities across the engine.

use super::{Disabled, Hidden};
use crate::prelude::*;
use crate::{d2, reflect::WorldReflect};

fn at(x: f32) -> d2::Transform {
    d2::Transform::at(vec2(x, 0.0))
}

/// Three entities, each under the one before.
fn chain(world: &mut World) -> [Entity; 3] {
    let all = [0.0, 1.0, 2.0].map(|x| world.spawn((at(x),)));
    world.set_parent(all[1], all[0]).unwrap();
    world.set_parent(all[2], all[1]).unwrap();
    all
}

fn hidden(world: &World, all: [Entity; 3]) -> [bool; 3] {
    all.map(|e| world.is_hidden(e))
}

#[test]
fn hiding_passes_down_and_each_comes_back_as_it_was() {
    let mut world = World::new();
    let all @ [a, b, c] = chain(&mut world);
    assert!(world.set_hidden(b, true));
    assert_eq!(hidden(&world, all), [false, true, true]);
    world.set_hidden(a, true);
    world.update_hierarchy();
    assert_eq!(hidden(&world, all), [true; 3]);
    world.set_hidden(a, false);
    assert_eq!(
        hidden(&world, all),
        [false, true, true],
        "the middle one was hidden itself"
    );
    world.set_hidden(b, false);
    assert_eq!(hidden(&world, all), [false; 3]);
    assert_eq!(world.query::<&Hidden>().count(), 0, "one that shows has no component");

    // A child takes on what its new parent is, at once.
    world.set_disabled(a, true);
    let late = world.spawn((at(5.0),));
    world.set_parent(late, c).unwrap();
    assert!(world.is_disabled(late));
    world.remove_parent(late);
    assert!(!world.is_disabled(late));
    world.despawn(late);
    assert!(!world.set_disabled(late, true), "a dead entity");
}

#[test]
fn a_component_put_on_by_hand_or_by_a_file_is_passed_on_by_the_update() {
    let mut world = World::new();
    let all @ [a, b, _] = chain(&mut world);
    world.update_hierarchy();
    world.insert(
        a,
        Hidden {
            itself: true,
            parent: false,
        },
    );
    world.update_hierarchy();
    assert_eq!(hidden(&world, all), [true; 3]);
    world.remove::<Hidden>(a);
    world.update_hierarchy();
    assert_eq!(hidden(&world, all), [false; 3]);
    // A new link under a hidden entity, made without `set_parent`.
    world.set_hidden(b, true);
    let late = world.spawn((at(9.0), crate::attach::Attached::to(b)));
    world.update_hierarchy();
    assert!(world.is_hidden(late));
    world.remove::<crate::attach::Attached>(late);
    world.update_hierarchy();
    assert!(!world.is_hidden(late));
}

#[test]
fn a_disabled_child_still_follows_its_parent() {
    let mut world = World::new();
    let [a, b, _] = chain(&mut world);
    world.update_hierarchy();
    world.set_disabled(b, true);
    world.get_mut::<d2::Transform>(a).unwrap().position.x = 10.0;
    world.update_hierarchy();
    world.set_disabled(b, false);
    assert_eq!(world.get::<d2::Transform>(b).unwrap().position.x, 11.0);
}

#[test]
fn saves_and_the_world_hash_have_disabled_entities() {
    let mut ctx = Ctx::new(0.02, Vec2::ZERO);
    let [a, b, c] = chain(&mut ctx.world);
    ctx.world.set_disabled(b, true);
    ctx.world.set_hidden(a, true);
    let save = ctx.world.save().unwrap();
    let mut other = Ctx::new(0.02, Vec2::ZERO);
    other.world.load(&save).unwrap();
    other.world.update_hierarchy();
    assert_eq!(other.world.get::<Disabled>(b), ctx.world.get::<Disabled>(b));
    assert_eq!(
        other.world.get::<Disabled>(c),
        Some(&Disabled {
            itself: false,
            parent: true
        })
    );
    assert_eq!(hidden(&other.world, [a, b, c]), [true; 3]);
    other.world.set_disabled(b, false);
    other.world.set_hidden(a, false);
    assert!(!other.world.is_disabled(c) && !other.world.is_hidden(c));
}

#[test]
fn hidden_and_disabled_sprites_and_lights_are_not_drawn() {
    let mut ctx = Ctx::new(0.02, vec2(100.0, 100.0));
    let sprite = |ctx: &mut Ctx, x| {
        let texture = crate::texture::Texture::new(0, 4, 4);
        ctx.world.spawn((at(x), d2::Sprite::new(texture)))
    };
    let (a, b) = (sprite(&mut ctx, 0.0), sprite(&mut ctx, 1.0));
    let drawn = |ctx: &mut Ctx| {
        ctx.gfx.draw_list.clear();
        ctx.draw_world_sprites();
        ctx.gfx.draw_list.len()
    };
    assert_eq!(drawn(&mut ctx), 2);
    ctx.world.set_hidden(a, true);
    assert_eq!(drawn(&mut ctx), 1);
    ctx.world.set_disabled(b, true);
    assert_eq!(drawn(&mut ctx), 0);
    ctx.world.set_hidden(a, false);
    ctx.world.set_disabled(b, false);
    assert_eq!(drawn(&mut ctx), 2);
}

#[test]
fn particles_go_on_while_hidden_and_wait_while_disabled() {
    let mut ctx = Ctx::new(0.02, Vec2::ZERO);
    let e = ctx.world.spawn((
        at(0.0),
        d2::ParticleEmitter::new(d2::ParticleSettings {
            rate: 100.0,
            ..Default::default()
        }),
    ));
    let live = |ctx: &mut Ctx| {
        ctx.update_particles2d(crate::time::Passed::all(0.1));
        ctx.world.get::<d2::ParticleEmitter>(e).unwrap().live_count()
    };
    let first = live(&mut ctx);
    ctx.world.set_hidden(e, true);
    let second = live(&mut ctx);
    assert!(first > 0 && second > first, "{first}, {second}");
    ctx.world.set_disabled(e, true);
    assert_eq!(live(&mut ctx), second);
    ctx.world.set_disabled(e, false);
    assert!(live(&mut ctx) > second);
}

/// Entities of the physics tests, and the heights a falling ball had.
#[cfg(any(feature = "physics", feature = "physics3d"))]
#[derive(Default)]
struct Fall {
    ball: Option<Entity>,
    floor: Option<Entity>,
    heights: Vec<f32>,
    touches: usize,
}

#[cfg(any(feature = "physics", feature = "physics3d"))]
const GRAVITY: f32 = 10.0;

/// A ball falls for 10 steps, is disabled for 10, falls on for 5; then the
/// floor under it is disabled, and later enabled again.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn script(tick: usize, fall: &Fall, world: &mut World) {
    let (ball, floor) = (fall.ball.unwrap(), fall.floor.unwrap());
    match tick {
        10 => assert!(world.set_disabled(ball, true)),
        20 => assert!(world.set_disabled(ball, false)),
        _ => {}
    }
    if tick == 200 {
        world.set_disabled(floor, true);
    }
}

#[cfg(any(feature = "physics", feature = "physics3d"))]
fn check(fall: &Fall) {
    let h = &fall.heights;
    assert!(h[9] < h[5], "it falls");
    assert_eq!(h[11..19], [h[10]; 8], "it holds its place while disabled");
    let (before, after) = (h[9] - h[8], h[21] - h[20]);
    assert!(
        after < before && after > before * 1.5,
        "it goes on at the speed it had: {before} then {after}"
    );
    assert!((h[190] - h[199]).abs() < 1e-3, "it lies on the floor");
    assert!(h[230] < h[199] - 1.0, "a disabled floor holds nothing");
    assert!(fall.touches >= 1, "touching it was reported");
}

#[cfg(feature = "physics")]
#[test]
fn a_disabled_2d_body_holds_and_goes_on_with_its_speed() {
    let mut world = Game::new("off", 1, 1)
        .physics(vec2(0.0, -GRAVITY))
        .sim_system(|ctx: &mut Ctx| {
            let touches = ctx.events.read::<CollisionStarted>().len();
            ctx.world.resource_scope::<Fall, _>(|world, fall| {
                fall.touches += touches;
                script(fall.heights.len(), fall, world);
                let y = world.get::<d2::Transform>(fall.ball.unwrap()).unwrap().position.y;
                fall.heights.push(y);
            });
        })
        .run_headless_with(240, |ctx| {
            let ball = (
                d2::Transform::at(vec2(0.0, 5.0)),
                d2::RigidBody::dynamic(),
                d2::Collider::circle(0.5),
            );
            let ball = ctx.world.spawn(ball);
            let floor = (
                d2::Transform::at(Vec2::ZERO),
                d2::RigidBody::fixed(),
                d2::Collider::rect(vec2(20.0, 1.0)),
            );
            let floor = ctx.world.spawn(floor);
            ctx.world.insert_resource(Fall {
                ball: Some(ball),
                floor: Some(floor),
                ..Default::default()
            });
        });
    check(world.resource_mut::<Fall>());
}

#[cfg(feature = "physics3d")]
#[test]
fn a_disabled_3d_body_holds_and_goes_on_with_its_speed() {
    use crate::d3;
    let mut world = Game::new("off", 1, 1)
        .physics3d(vec3(0.0, -GRAVITY, 0.0))
        .sim_system(|ctx: &mut Ctx| {
            let touches = ctx.events.read::<CollisionStarted>().len();
            ctx.world.resource_scope::<Fall, _>(|world, fall| {
                fall.touches += touches;
                script(fall.heights.len(), fall, world);
                let y = world.get::<d3::Transform>(fall.ball.unwrap()).unwrap().position.y;
                fall.heights.push(y);
            });
        })
        .run_headless_with(240, |ctx| {
            let ball = (
                d3::Transform::at(vec3(0.0, 5.0, 0.0)),
                d3::RigidBody::dynamic(),
                d3::Collider::sphere(0.5),
            );
            let ball = ctx.world.spawn(ball);
            let floor = (
                d3::Transform::default(),
                d3::RigidBody::fixed(),
                d3::Collider::cuboid(vec3(10.0, 0.5, 10.0)),
            );
            let floor = ctx.world.spawn(floor);
            ctx.world.insert_resource(Fall {
                ball: Some(ball),
                floor: Some(floor),
                ..Default::default()
            });
        });
    check(world.resource_mut::<Fall>());
}

/// A body that was disabled goes where it was put meanwhile, also with the
/// whole world looked at (a restored state).
#[cfg(feature = "physics3d")]
#[test]
fn a_disabled_3d_body_goes_where_it_was_put() {
    use crate::d3;
    let ends = [false, true].map(|reload| {
        let mut world = Game::new("off", 1, 1)
            .physics3d(Vec3::ZERO)
            .sim_system(move |ctx: &mut Ctx| {
                let e = ctx
                    .world
                    .query::<Entity>()
                    .include_disabled()
                    .filter::<With<d3::RigidBody>>()
                    .iter()
                    .next()
                    .unwrap();
                match ctx.time.sim_tick() {
                    2 => drop(ctx.world.set_disabled(e, true)),
                    4 => ctx.world.get_mut::<d3::Transform>(e).unwrap().position.x = 50.0,
                    5 if reload => {
                        let save = ctx.world.save().unwrap();
                        ctx.world.load(&save).unwrap();
                    }
                    8 => {
                        assert_eq!(ctx.world.get::<d3::Transform>(e).unwrap().position.x, 50.0);
                        ctx.world.set_disabled(e, false);
                    }
                    _ => {}
                }
            })
            .run_headless_with(12, |ctx| {
                ctx.world.spawn((
                    d3::Transform::default(),
                    d3::RigidBody::dynamic(),
                    d3::Collider::sphere(0.5),
                    d3::Velocity::linear(Vec3::X),
                ));
            });
        world.query::<&d3::Transform>().iter().next().unwrap().position.x
    });
    assert!(ends[0] > 50.0 && ends[0] < 51.0, "{ends:?}");
    assert_eq!(ends[0], ends[1]);
}

#[cfg(feature = "3d")]
#[test]
fn what_a_joint_holds_goes_with_the_skeleton() {
    use crate::anim::{AttachToJoint, Skeleton, SkeletonJoint};
    let mut world = World::new();
    let skeleton = Skeleton::new(vec![SkeletonJoint::new("hand", None)]);
    let body = world.spawn((crate::d3::Transform::default(), skeleton));
    let sword = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    world.set_hidden(body, true);
    assert!(world.is_hidden(sword));
    let hat = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    world.update_hierarchy();
    assert!(world.is_hidden(hat), "one it was given since");
    world.set_hidden(body, false);
    assert!(!world.is_hidden(sword) && !world.is_hidden(hat));
}

/// A world with a skeleton, and a sword in its hand.
#[cfg(feature = "3d")]
fn armed() -> (World, Entity, Entity) {
    use crate::anim::{AttachToJoint, Skeleton, SkeletonJoint};
    let mut world = World::new();
    let skeleton = Skeleton::new(vec![SkeletonJoint::new("hand", None)]);
    let body = world.spawn((crate::d3::Transform::default(), skeleton));
    let sword = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    (world, body, sword)
}

#[cfg(feature = "3d")]
#[test]
fn what_is_taken_off_a_joint_comes_back() {
    use crate::anim::AttachToJoint;
    // Also when it is taken off before the hierarchy was ever updated.
    for updated in [false, true] {
        let (mut world, body, sword) = armed();
        if updated {
            world.update_hierarchy();
        }
        world.set_hidden(body, true);
        world.set_disabled(body, true);
        assert!(world.is_hidden(sword) && world.is_disabled(sword));
        world.remove::<AttachToJoint>(sword);
        world.update_hierarchy();
        assert!(!world.is_hidden(sword) && !world.is_disabled(sword));
        assert!(world.is_hidden(body) && world.is_disabled(body));
    }

    // Asked for by hand, it doesn't wait for the update.
    let (mut world, body, sword) = armed();
    world.set_hidden(body, true);
    world.remove::<AttachToJoint>(sword);
    world.set_hidden(sword, false);
    assert!(!world.is_hidden(sword));

    // Hidden itself, or under something else that is hidden, it stays so.
    let (mut world, body, sword) = armed();
    let chest = world.spawn((crate::d3::Transform::default(),));
    world.set_hidden(chest, true);
    world.set_hidden(sword, true);
    world.set_hidden(body, true);
    world.remove::<AttachToJoint>(sword);
    world.update_hierarchy();
    assert!(world.is_hidden(sword), "itself");
    world.set_parent(sword, chest).unwrap();
    world.set_hidden(sword, false);
    world.update_hierarchy();
    assert!(world.is_hidden(sword), "in the chest");
}

#[cfg(feature = "3d")]
#[test]
fn a_joint_given_something_between_two_switches_passes_it_on() {
    use crate::anim::{AttachToJoint, Skeleton, SkeletonJoint};
    let (mut world, first, _) = armed();
    world.set_disabled(first, true); // looks up what joints hold
    let mut last = first;
    for _ in 0..3 {
        // A pool being filled: spawned, armed and put to sleep one by one.
        let skeleton = Skeleton::new(vec![SkeletonJoint::new("hand", None)]);
        let body = world.spawn((crate::d3::Transform::default(), skeleton));
        let gun = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
        world.set_disabled(body, true);
        assert!(world.is_disabled(gun));
        // From one hand to the next.
        world.insert(gun, AttachToJoint::new(last, 0));
        world.set_disabled(body, false);
        world.set_disabled(last, false);
        assert!(!world.is_disabled(gun));
        world.set_disabled(last, true);
        assert!(world.is_disabled(gun));
        last = body;
    }
}

#[cfg(feature = "3d")]
#[test]
fn a_restored_snapshot_looks_up_what_joints_hold_again() {
    use crate::anim::AttachToJoint;
    let (mut world, body, sword) = armed();
    world.update_hierarchy();
    let mut saved = ponko_ecs::WorldSnapshot::new();
    world.save_snapshot(&mut saved).unwrap();
    world.remove::<AttachToJoint>(sword);
    world.set_hidden(body, true);
    assert!(!world.is_hidden(sword));
    world.restore_snapshot(&saved).unwrap();
    world.set_hidden(body, true);
    assert!(world.is_hidden(sword));
}

#[cfg(feature = "physics3d")]
#[test]
fn a_ragdolls_bodies_rest_with_it() {
    use crate::anim::{Skeleton, SkeletonJoint};
    use crate::d3::{Ragdoll, RagdollBone, Transform};
    Game::new("off", 1, 1)
        .physics3d(Vec3::ZERO)
        .run_headless_with(1, |ctx| {
            let skeleton = Skeleton::new(vec![
                SkeletonJoint::new("hips", None).with_rest(Transform::at(vec3(0.0, 1.0, 0.0))),
                SkeletonJoint::new("head", 0).with_rest(Transform::at(vec3(0.0, 0.8, 0.0))),
            ]);
            let e = ctx.world.spawn((Transform::default(), skeleton));
            ctx.start_ragdoll(e, &[RagdollBone::new("hips", 0.15), RagdollBone::new("head", 0.1)])
                .unwrap();
            let parts: Vec<Entity> = ctx.world.get::<Ragdoll>(e).unwrap().parts().collect();
            assert_eq!(parts.len(), 3, "two bodies and a joint");
            ctx.world.set_disabled(e, true);
            assert!(parts.iter().all(|&p| ctx.world.is_disabled(p)));
            ctx.world.set_disabled(e, false);
            assert!(!parts.iter().any(|&p| ctx.world.is_disabled(p)));
        });
}
