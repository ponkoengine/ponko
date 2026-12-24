#![cfg(feature = "physics3d")]
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::Transform;
#[allow(unused_imports)]
#[cfg(feature = "physics3d")]
use ponko::d3::{Collider, Joint, RigidBody};
use ponko::prelude::*;

#[test]
fn guide_joint_and_dominance_snippets_compile_and_step() {
    Game::new("joints", 1, 1)
        .physics3d(Vec3::ZERO)
        .run_headless_with(5, |ctx| {
            // ANCHOR: joints
            let post = ctx.world.spawn((
                Transform::at(vec3(0.0, 1.0, 0.0)),
                Collider::cuboid(vec3(0.1, 2.0, 0.1)),
            ));
            let door = ctx.world.spawn((
                Transform::at(vec3(0.55, 1.0, 0.0)),
                RigidBody::dynamic(),
                Collider::cuboid(vec3(1.0, 1.9, 0.05)),
            ));
            // At the door's edge, a quarter turn each way, and a spring that closes it.
            let hinge = Joint::hinge(post, door)
                .axis(Vec3::Y)
                .limits(-1.57, 1.57)
                .spring(20.0, 5.0);
            let joint = ctx.world.spawn((hinge, Transform::at(vec3(0.05, 1.0, 0.0))));
            // Despawn `joint` and the door falls.
            // ANCHOR_END: joints
            assert!(ctx.world.get::<Joint>(joint).is_some());
            // ANCHOR: dominance
            let pusher = RigidBody::dynamic().dominance(1);
            let pushed = RigidBody::dynamic(); // group 0
            // Both remain dynamic: gravity, walls and equal-group bodies still affect them.
            ctx.world
                .spawn((Transform::at(Vec3::X * 3.0), pusher, Collider::cuboid(Vec3::ONE)));
            ctx.world
                .spawn((Transform::at(Vec3::X * 4.0), pushed, Collider::cuboid(Vec3::ONE)));
            // ANCHOR_END: dominance
        });
}
