//! `World::copy_into` and `WorldCopy`: a read-only copy is the world as it
//! was at the call (values, ids, order, allocator), whatever the world does
//! after, and components left out cost nothing and need no `Clone`.

mod common;

use std::sync::atomic::{AtomicIsize, Ordering};

use common::{Pos, Rng, Vel};
use ponko_ecs::*;

#[derive(Component, Clone, Debug, PartialEq)]
struct Name(String);

#[derive(Component, Debug)]
struct Socket(#[allow(dead_code)] u32); // not Clone

/// Counts live values, so every copy is dropped exactly once.
static LIVE: AtomicIsize = AtomicIsize::new(0);

#[derive(Component, Debug)]
struct Counted(u32);

impl Clone for Counted {
    fn clone(&self) -> Self {
        LIVE.fetch_add(1, Ordering::Relaxed);
        Counted(self.0)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

fn counted(n: u32) -> Counted {
    LIVE.fetch_add(1, Ordering::Relaxed);
    Counted(n)
}

/// Like `Counted`, with its own count, for the test whose clone panics
/// (tests run at the same time).
static FRAGILE_LIVE: AtomicIsize = AtomicIsize::new(0);

#[derive(Component, Debug)]
struct Fragile(u32);

impl Clone for Fragile {
    fn clone(&self) -> Self {
        assert_ne!(self.0, 666, "this value refuses to be cloned");
        FRAGILE_LIVE.fetch_add(1, Ordering::Relaxed);
        Fragile(self.0)
    }
}

impl Drop for Fragile {
    fn drop(&mut self) {
        FRAGILE_LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

fn fragile(n: u32) -> Fragile {
    FRAGILE_LIVE.fetch_add(1, Ordering::Relaxed);
    Fragile(n)
}

/// A world's rows and arrangement.
type State = (Vec<(Entity, Option<Pos>, Option<Vel>, Option<String>)>, Vec<u8>);

/// Everything a reader can tell about a world's entities: ids, values and
/// query order, and the arrangement (slots, rows, allocator).
fn state(world: &World) -> State {
    let mut rows = Vec::new();
    world
        .query_ref::<(Entity, Option<&Pos>, Option<&Vel>, Option<&Name>)>()
        .for_each(|(e, p, v, n)| rows.push((e, p.copied(), v.copied(), n.map(|n| n.0.clone()))));
    let mut arrangement = Vec::new();
    world.save_arrangement(&mut arrangement);
    (rows, arrangement)
}

#[test]
fn a_copy_reads_like_the_world_at_the_call() {
    let mut world = World::new();
    let mut ids = Vec::new();
    for i in 0..100 {
        let e = world.spawn((Pos(i as f32, 0.0),));
        if i % 2 == 0 {
            world.insert(e, Vel(1.0, i as f32));
        }
        if i % 3 == 0 {
            world.insert(e, Name(format!("e{i}")));
        }
        ids.push(e);
    }
    for &e in ids.iter().step_by(7) {
        world.despawn(e);
    }
    let then = state(&world);
    let mut copy = WorldCopy::new();
    world.copy_into(&mut copy, |_| true).unwrap();
    assert_eq!(state(copy.world()), then);

    // The world goes on; the copy stays as it was.
    world.query::<&mut Pos>().for_each(|p| p.0 += 100.0);
    world.query::<&mut Name>().for_each(|n| n.0.push('!'));
    world.spawn((Vel(0.0, 0.0),));
    world.despawn(ids[1]);
    assert_eq!(state(copy.world()), then);
    assert_ne!(state(&world), then);
}

#[test]
fn copies_follow_structural_changes_and_reuse_their_memory() {
    let mut world = World::new();
    let mut rng = Rng::new(7);
    let mut copy = WorldCopy::new();
    let mut alive: Vec<Entity> = Vec::new();
    for round in 0..40 {
        // A mix of spawns, despawns and moves between archetypes, so slots
        // are made, emptied, reclaimed and reused between copies.
        for _ in 0..rng.below(60) {
            let e = match rng.below(4) {
                0 => world.spawn((Pos(round as f32, 1.0),)),
                1 => world.spawn((Pos(1.0, 2.0), Vel(3.0, 4.0))),
                2 => world.spawn((Name(format!("r{round}")),)),
                _ => world.spawn((Vel(0.5, 0.5), Name("v".into()))),
            };
            alive.push(e);
        }
        for _ in 0..rng.below(40) {
            if alive.is_empty() {
                break;
            }
            let e = alive.swap_remove(rng.below(alive.len()));
            match rng.below(3) {
                0 => {
                    world.despawn(e);
                }
                1 => {
                    world.insert(e, Vel(9.0, 9.0));
                    alive.push(e);
                }
                _ => {
                    world.remove::<Pos>(e);
                    alive.push(e);
                }
            }
        }
        world.copy_into(&mut copy, |_| true).unwrap();
        assert_eq!(state(copy.world()), state(&world), "round {round}");
    }
}

#[test]
fn left_out_components_are_there_in_name_only() {
    let mut world = World::new();
    let e = world.spawn((Pos(1.0, 2.0), Socket(3)));
    world.spawn((Socket(4),));
    let pos = world.component_id::<Pos>().unwrap();
    let mut copy = WorldCopy::new();
    // A component that isn't Clone can be left out.
    world.copy_into(&mut copy, |id| id == pos).unwrap();
    let w = copy.world();
    assert_eq!(w.get::<Pos>(e), Some(&Pos(1.0, 2.0)));
    assert!(w.get::<Socket>(e).is_none());
    assert_eq!(w.query_ref::<&Socket>().iter().count(), 0);
    assert_eq!(w.len(), 2);
    // Same archetypes, so the same arrangement (it names the components).
    let (mut a, mut b) = (Vec::new(), Vec::new());
    world.save_arrangement(&mut a);
    w.save_arrangement(&mut b);
    assert_eq!(a, b);
}

#[test]
fn picking_a_component_that_cant_be_copied_changes_nothing() {
    let mut world = World::new();
    let e = world.spawn((Pos(1.0, 2.0),));
    let mut copy = WorldCopy::new();
    world.copy_into(&mut copy, |_| true).unwrap();
    world.spawn((Socket(1),));
    let err = world.copy_into(&mut copy, |_| true).unwrap_err();
    assert!(matches!(&err, SnapshotError::NotCloneable { component } if component.contains("Socket")));
    // The copy is the earlier one still.
    assert_eq!(copy.world().len(), 1);
    assert_eq!(copy.world().get::<Pos>(e), Some(&Pos(1.0, 2.0)));
}

#[test]
fn values_with_destructors_are_dropped_once() {
    let before = LIVE.load(Ordering::Relaxed);
    {
        let mut world = World::new();
        for i in 0..50 {
            world.spawn((counted(i), Pos(0.0, 0.0)));
        }
        let mut copy = WorldCopy::new();
        for _ in 0..3 {
            world.copy_into(&mut copy, |_| true).unwrap();
        }
        assert_eq!(
            copy.world().query_ref::<&Counted>().iter().map(|c| c.0).sum::<u32>(),
            (0..50).sum()
        );
        // Another choice of components starts the copy over.
        let pos = world.component_id::<Pos>().unwrap();
        world.copy_into(&mut copy, |id| id == pos).unwrap();
        world.copy_into(&mut copy, |_| true).unwrap();
    }
    assert_eq!(LIVE.load(Ordering::Relaxed), before);
}

#[test]
fn a_panicking_clone_leaves_the_copy_empty_and_usable() {
    let before = FRAGILE_LIVE.load(Ordering::Relaxed);
    {
        let mut world = World::new();
        for i in 0..10 {
            world.spawn((fragile(i),));
        }
        let bad = world.spawn((fragile(666), Pos(0.0, 0.0)));
        let mut copy = WorldCopy::new();
        copy.insert_resource(5u8);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            world.copy_into(&mut copy, |_| true).unwrap();
        }));
        assert!(panicked.is_err());
        assert!(copy.world().is_empty());
        assert_eq!(copy.world().get_resource::<u8>(), Some(&5), "resources stay");
        world.despawn(bad);
        world.copy_into(&mut copy, |_| true).unwrap();
        assert_eq!(copy.world().len(), 10);
    }
    // The values cloned before the panic are leaked, never dropped twice.
    assert!(FRAGILE_LIVE.load(Ordering::Relaxed) >= before);
}

#[test]
fn a_copy_can_switch_worlds() {
    let mut a = World::new();
    a.spawn((Name("a".into()),));
    let mut b = World::new();
    b.register::<Vel>();
    b.spawn((Pos(1.0, 1.0), Name("b".into())));
    let mut copy = WorldCopy::new();
    a.copy_into(&mut copy, |_| true).unwrap();
    assert_eq!(state(copy.world()), state(&a));
    b.copy_into(&mut copy, |_| true).unwrap();
    assert_eq!(state(copy.world()), state(&b));
    a.copy_into(&mut copy, |_| true).unwrap();
    assert_eq!(state(copy.world()), state(&a));
}

#[test]
fn a_copy_is_read_on_another_thread_while_the_world_changes() {
    let mut world = World::new();
    for i in 0..1000 {
        world.spawn((Pos(i as f32, 0.0), Name(i.to_string())));
    }
    let then = state(&world);
    let mut copy = WorldCopy::new();
    world.copy_into(&mut copy, |_| true).unwrap();
    let reader = std::thread::spawn(move || state(copy.world()));
    for _ in 0..10 {
        world.query::<(&mut Pos, &mut Name)>().for_each(|(p, n)| {
            p.0 += 1.0;
            n.0.push('x');
        });
    }
    assert_eq!(reader.join().unwrap(), then);
}
