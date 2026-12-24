//! Components whose destructor panics: when the game catches the panic, the
//! value is gone from the world and is never dropped again, and the others are
//! still dropped.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use ponko_ecs::{Component, Entity, World};

thread_local! {
    /// The number of every value dropped, in order.
    static DROPPED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Panics when it is dropped if its number is `BAD`.
#[derive(Component)]
struct Value(u32, #[allow(dead_code)] Box<u32>);

const BAD: u32 = 7;

impl Drop for Value {
    fn drop(&mut self) {
        DROPPED.with_borrow_mut(|d| d.push(self.0));
        assert!(self.0 != BAD, "a destructor that panics");
    }
}

#[derive(Component)]
struct Name(#[allow(dead_code)] String);

/// Three entities, `bad` of which has the value that panics; `act` panics
/// once, and every value was dropped once when the world is gone.
fn once_each(bad: usize, act: impl FnOnce(&mut World, Entity)) {
    DROPPED.take();
    let mut world = World::new();
    let all: Vec<Entity> = (0..3)
        .map(|i| {
            let n = if i == bad { BAD } else { i as u32 };
            world.spawn((Name(format!("{i}")), Value(n, Box::new(n))))
        })
        .collect();
    let caught = catch_unwind(AssertUnwindSafe(|| act(&mut world, all[bad])));
    assert!(caught.is_err(), "the destructor's panic comes through");
    for (i, &e) in all.iter().enumerate() {
        if i != bad && world.is_alive(e) {
            assert_eq!(
                world.get::<Value>(e).unwrap().0,
                i as u32,
                "the others are where they were"
            );
        }
    }
    drop(world);
    let mut dropped = DROPPED.take();
    dropped.sort_unstable();
    let (before, len) = (dropped.clone(), dropped.len());
    dropped.dedup();
    assert_eq!(dropped.len(), len, "dropped twice: {before:?}");
    for i in 0..3 {
        let n = if i == bad { BAD } else { i as u32 };
        assert!(dropped.contains(&n), "{n} was never dropped: {before:?}");
    }
}

#[test]
fn a_despawn() {
    for bad in 0..3 {
        once_each(bad, |world, e| {
            world.despawn(e);
        });
    }
}

#[test]
fn the_last_entity_of_its_kind() {
    once_each(1, |world, e| {
        world.insert(e, Marker);
        world.despawn(e);
    });
}

#[derive(Component)]
struct Marker;

#[test]
fn a_removed_component() {
    once_each(0, |world, e| drop(world.remove::<Value>(e)));
}

#[test]
fn a_replaced_component() {
    once_each(0, |world, e| {
        world.insert(e, Value(20, Box::new(20)));
    });
}

#[test]
fn clearing_the_world() {
    once_each(1, |world, _| world.clear());
}

#[test]
fn dropping_the_world() {
    once_each(1, |world, _| drop(std::mem::take(world)));
}
