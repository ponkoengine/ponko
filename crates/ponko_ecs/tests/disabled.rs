//! Entities that are switched off: queries skip them unless they ask.

use ponko_ecs::*;

#[derive(Component, Clone, Debug, PartialEq)]
struct Speed(f32);
#[derive(Component)]
struct Enemy;
#[derive(Component, Clone)]
#[component(disables)]
struct Off;

/// An enemy that is on, one that is off, and something else that is on.
fn world() -> (World, [Entity; 3]) {
    let mut world = World::new();
    let on = world.spawn((Speed(1.0), Enemy));
    let off = world.spawn((Speed(2.0), Enemy, Off));
    let other = world.spawn((Speed(3.0),));
    (world, [on, off, other])
}

fn sorted(mut found: Vec<Entity>) -> Vec<Entity> {
    found.sort_unstable();
    found
}

#[test]
fn a_query_skips_disabled_entities_unless_it_asks_for_them() {
    let (mut world, [on, off, other]) = world();
    assert_eq!(sorted(world.query::<Entity>().iter().collect()), [on, other]);
    assert_eq!(world.query::<&Speed>().filter::<With<Enemy>>().count(), 1);
    assert_eq!(world.query::<&Speed>().get(off), None);
    let mut seen = 0.0;
    world.query::<&mut Speed>().for_each(|s| seen += s.0);
    assert_eq!(seen, 4.0);

    assert_eq!(world.query::<Entity>().include_disabled().count(), 3);
    assert_eq!(world.query::<&Speed>().include_disabled().get(off), Some(&Speed(2.0)));
    assert_eq!(
        world.query::<Entity>().filter::<With<Off>>().iter().collect::<Vec<_>>(),
        [off]
    );
    assert_eq!(world.query::<(Entity, &Off)>().count(), 1);
    assert_eq!(world.query::<(Entity, Option<&Off>)>().count(), 3);
    assert_eq!(
        world
            .query::<Entity>()
            .filter::<Or<(With<Off>, Without<Enemy>)>>()
            .count(),
        2
    );
    assert_eq!(world.query::<Entity>().filter::<Without<Off>>().count(), 2);

    // Reading one entity isn't a query.
    assert_eq!(world.get::<Speed>(off), Some(&Speed(2.0)));

    world.remove::<Off>(off);
    assert_eq!(world.query::<Entity>().count(), 3);
}

#[test]
fn shared_and_dynamic_queries_skip_them_too() {
    let (mut world, [_, off, _]) = world();
    assert_eq!(world.query_ref::<&Speed>().iter().count(), 2);
    assert_eq!(world.query_ref::<&Speed>().include_disabled().iter().count(), 3);
    assert_eq!(
        world
            .query_ref::<Entity>()
            .filter::<With<Off>>()
            .iter()
            .collect::<Vec<_>>(),
        [off]
    );
    ViewState::new().read::<Speed>().run(&mut world, |mut view| {
        assert_eq!(view.query::<&Speed>().count(), 2);
        assert_eq!(view.query::<&Speed>().include_disabled().count(), 3);
    });

    let (speed, disabled) = (
        world.component_id::<Speed>().unwrap(),
        world.component_id::<Off>().unwrap(),
    );
    let ids = [speed];
    let count = |world: &mut World, query: ChunkQuery<'_>| {
        let mut n = 0;
        world.raw().query_chunks(query, |chunk| n += chunk.entities.len());
        n
    };
    assert_eq!(count(&mut world, ChunkQuery::new(&ids)), 2);
    assert_eq!(count(&mut world, ChunkQuery::new(&ids).include_disabled()), 3);
    let filter = DynFilter::With(disabled).compile().unwrap();
    assert_eq!(count(&mut world, ChunkQuery::new(&ids).filter(&filter)), 1);
    let mut n = 0;
    world.raw().for_each_chunk(&ids, |chunk| n += chunk.entities.len());
    assert_eq!(n, 2);
}

#[test]
fn the_archetype_index_keeps_the_two_kinds_of_query_apart() {
    let (mut world, _) = world();
    let mut policy = QueryCachePolicy::new();
    policy.min_archetypes = 0;
    policy.max_match_percent = 100;
    world.set_query_cache_policy(policy);
    for _ in 0..3 {
        assert_eq!(world.query::<&Speed>().cached().count(), 2);
        assert_eq!(world.query::<&Speed>().include_disabled().cached().count(), 3);
        let mut n = 0;
        let ids = [world.component_id::<Speed>().unwrap()];
        world
            .raw()
            .query_chunks(ChunkQuery::new(&ids), |chunk| n += chunk.entities.len());
        assert_eq!(n, 2);
    }
}

#[test]
fn many_entities_can_be_spawned_disabled() {
    let mut world = World::new();
    let all: Vec<Entity> = (0..100).map(|i| world.spawn((Speed(i as f32), Off))).collect();
    for (i, &e) in all.iter().enumerate() {
        assert_eq!(world.get::<Speed>(e), Some(&Speed(i as f32)));
    }
    assert_eq!(world.query::<&Speed>().count(), 0);
}

#[cfg(feature = "parallel")]
#[test]
fn parallel_loops_skip_them() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let mut world = World::new();
    for i in 0..3000 {
        let e = world.spawn((Speed(1.0),));
        if i % 3 == 0 {
            world.insert(e, Off);
        }
    }
    let n = AtomicUsize::new(0);
    world.query::<&mut Speed>().par_for_each(|_| {
        n.fetch_add(1, Relaxed);
    });
    assert_eq!(n.into_inner(), 2000);
}
