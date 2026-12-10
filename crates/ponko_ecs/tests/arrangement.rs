//! World arrangements: `World::save_arrangement` and
//! `World::restore_arrangement`, which let a copy of a world loaded from a
//! save of its values go on exactly as the original.

use ponko_ecs::{ArrangementError, Component, Entity, World};

#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct A(i32);
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct B(i32);
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct C(i32);
/// What the copy spawns entities with before their components.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct Scratch;
/// On the original only, for the "a component the copy never registered" case.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct OnlyThere;

/// A copy of `world`'s A, B and C values, entity by entity in reverse id
/// order and a component at a time, as a load from a save may place them:
/// other archetype slots, other rows.
fn copy_values(world: &mut World) -> World {
    let mut copy = World::new();
    // Registered in another order than the original: other component ids.
    copy.register::<C>();
    copy.register::<B>();
    copy.register::<A>();
    let mut all: Vec<Entity> = world.query::<Entity>().iter().collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.to_bits()));
    for e in all {
        let (a, b, c) = (
            world.get::<A>(e).copied(),
            world.get::<B>(e).copied(),
            world.get::<C>(e).copied(),
        );
        // Through a scratch component: entities may have none of A, B, C.
        assert!(copy.spawn_at(e, (Scratch,)));
        copy.remove::<Scratch>(e);
        if let Some(c) = c {
            copy.insert(e, c);
        }
        if let Some(b) = b {
            copy.insert(e, b);
        }
        if let Some(a) = a {
            copy.insert(e, a);
        }
    }
    copy
}

/// An entity and its values.
type Visited = (Entity, Option<A>, Option<B>, Option<C>);

/// Every entity in the order queries visit it, with its values.
fn visit(world: &mut World) -> Vec<Visited> {
    world
        .query::<(Entity, Option<&A>, Option<&B>, Option<&C>)>()
        .iter()
        .map(|(e, a, b, c)| (e, a.copied(), b.copied(), c.copied()))
        .collect()
}

/// A deterministic stream of spawns, despawns, component changes and
/// command buffer spawns: what a simulation does.
fn churn(world: &mut World, seed: u32, steps: u32) -> Vec<Entity> {
    let mut made = Vec::new();
    let mut x = seed;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    for step in 0..steps {
        let all: Vec<Entity> = world.query::<Entity>().iter().collect();
        let i = step as i32;
        match next() % 7 {
            0 | 1 => made.push(world.spawn((A(i),))),
            2 => made.push(world.spawn((A(i), B(i)))),
            3 if !all.is_empty() => {
                world.despawn(all[next() as usize % all.len()]);
            }
            4 if !all.is_empty() => {
                world.insert(all[next() as usize % all.len()], C(i));
            }
            5 if !all.is_empty() => {
                world.remove::<A>(all[next() as usize % all.len()]);
            }
            _ => {
                let mut commands = world.commands();
                made.push(commands.spawn((B(i), C(i))));
                made.push(commands.spawn((A(i),)));
                world.apply(&mut commands);
            }
        }
    }
    made
}

#[test]
fn a_copy_goes_on_exactly_as_the_original() {
    let mut world = World::new();
    churn(&mut world, 7, 400);
    let mut copy = copy_values(&mut world);
    assert_ne!(
        visit(&mut copy),
        visit(&mut world),
        "a load alone visits in another order"
    );

    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);
    copy.restore_arrangement(&bytes).unwrap();
    assert_eq!(visit(&mut copy), visit(&mut world));

    // The same simulation from here: the same ids, the same order.
    for round in 0..5 {
        assert_eq!(churn(&mut copy, 99 + round, 200), churn(&mut world, 99 + round, 200));
        assert_eq!(visit(&mut copy), visit(&mut world), "round {round}");
    }
}

#[test]
fn archetypes_reclaimed_and_made_later_land_in_the_same_slots() {
    let mut world = World::new();
    // Many short-lived component sets: empty archetypes get reclaimed.
    for i in 0..300 {
        let e = world.spawn((A(i),));
        match i % 3 {
            0 => world.insert(e, B(i)),
            1 => world.insert(e, C(i)),
            _ => true,
        };
        if i % 2 == 0 {
            world.despawn(e);
        }
    }
    let mut copy = copy_values(&mut world);
    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);
    copy.restore_arrangement(&bytes).unwrap();
    let (x, y) = (world.spawn((B(1), C(1))), copy.spawn((B(1), C(1))));
    assert_eq!(x, y);
    assert_eq!(visit(&mut copy), visit(&mut world));
}

#[test]
fn a_damaged_arrangement_is_refused_and_changes_nothing() {
    let mut world = World::new();
    churn(&mut world, 3, 100);
    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);
    let mut copy = copy_values(&mut world);
    let before = visit(&mut copy);
    for cut in [0, 3, 5, bytes.len() / 2, bytes.len() - 1] {
        assert_eq!(
            copy.restore_arrangement(&bytes[..cut]),
            Err(ArrangementError::Damaged),
            "cut at {cut}"
        );
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(copy.restore_arrangement(&longer), Err(ArrangementError::Damaged));
    let mut other_version = bytes.clone();
    other_version[4] += 1;
    assert_eq!(copy.restore_arrangement(&other_version), Err(ArrangementError::Damaged));
    assert_eq!(visit(&mut copy), before, "unchanged");
    copy.restore_arrangement(&bytes).unwrap();
}

#[test]
fn a_component_the_copy_never_registered_is_named() {
    let mut world = World::new();
    let e = world.spawn((A(1), OnlyThere));
    world.despawn(e);
    world.spawn((A(2),));
    let mut copy = copy_values(&mut world);
    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);
    let Err(ArrangementError::UnknownComponent { name }) = copy.restore_arrangement(&bytes) else {
        panic!("refused")
    };
    assert!(name.ends_with("OnlyThere"), "{name}");
    copy.register::<OnlyThere>();
    copy.restore_arrangement(&bytes).unwrap();
}

#[test]
fn entities_with_other_components_or_unknown_ids_are_refused() {
    let mut world = World::new();
    let e = world.spawn((A(1), B(1)));
    world.spawn((A(2),));
    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);

    let mut copy = copy_values(&mut world);
    copy.remove::<B>(e);
    let Err(ArrangementError::OtherComponents { entity, components }) = copy.restore_arrangement(&bytes) else {
        panic!("refused")
    };
    assert_eq!(entity, e);
    assert!(components[0].ends_with("B"), "{components:?}");

    let mut copy = copy_values(&mut world);
    let stranger = copy.spawn((C(5),));
    assert_eq!(
        copy.restore_arrangement(&bytes),
        Err(ArrangementError::UnknownEntity { entity: stranger })
    );
}

#[test]
fn entities_the_save_left_out_keep_their_ids_out_of_use() {
    let mut world = World::new();
    let kept = world.spawn((A(1),));
    let left_out = world.spawn((C(2),));
    let mut copy = copy_values(&mut world);
    copy.despawn(left_out);
    let mut bytes = Vec::new();
    world.save_arrangement(&mut bytes);
    copy.restore_arrangement(&bytes).unwrap();
    assert!(copy.is_alive(kept) && !copy.is_alive(left_out));
    // The original still has it: the copy never hands its id out.
    let (x, y) = (world.spawn((A(3),)), copy.spawn((A(3),)));
    assert_eq!(x, y);
    assert_ne!(y.index(), left_out.index());
}
