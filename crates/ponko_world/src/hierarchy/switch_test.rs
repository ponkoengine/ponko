//! What is hidden or disabled passes on what hangs off it.

use super::{Hidden, WorldHierarchy as _};
use crate::d2;
use glam::vec2;
use ponko_ecs::{Entity, World};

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

#[cfg(feature = "3d")]
#[test]
fn what_a_joint_holds_goes_with_the_skeleton() {
    use ponko_base::joint::AttachToJoint;
    let mut world = World::new();
    let body = world.spawn((crate::d3::Transform::default(),));
    let sword = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    world.set_hidden(body, true);
    assert!(world.is_hidden(sword));
    let hat = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    world.update_hierarchy();
    assert!(world.is_hidden(hat), "one it was given since");
    world.set_hidden(body, false);
    assert!(!world.is_hidden(sword) && !world.is_hidden(hat));
}

/// A world with something that has joints, and a sword in its hand.
#[cfg(feature = "3d")]
fn armed() -> (World, Entity, Entity) {
    use ponko_base::joint::AttachToJoint;
    let mut world = World::new();
    let body = world.spawn((crate::d3::Transform::default(),));
    let sword = world.spawn((crate::d3::Transform::default(), AttachToJoint::new(body, 0)));
    (world, body, sword)
}

#[cfg(feature = "3d")]
#[test]
fn what_is_taken_off_a_joint_comes_back() {
    use ponko_base::joint::AttachToJoint;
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
    use ponko_base::joint::AttachToJoint;
    let (mut world, first, _) = armed();
    world.set_disabled(first, true); // looks up what joints hold
    let mut last = first;
    for _ in 0..3 {
        // A pool being filled: spawned, armed and put to sleep one by one.
        let body = world.spawn((crate::d3::Transform::default(),));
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
    use ponko_base::joint::AttachToJoint;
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
