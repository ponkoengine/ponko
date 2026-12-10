//! Copying a world of plain components into a `WorldCopy` that has held a
//! world of that shape allocates nothing. Its own test binary: it replaces
//! the global allocator. Only allocations on the thread inside
//! `allocations_in` are counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ponko_ecs::*;

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

fn note() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get().map(|n| n + 1)));
}

// SAFETY: forwards to the system allocator, only counting calls.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller's contract, forwarded.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, forwarded.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: the caller's contract, forwarded.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocations_in(f: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|n| n.set(Some(0)));
    f();
    ALLOCATIONS.with(|n| n.take()).unwrap()
}

#[derive(Clone, Copy, Component)]
struct P(#[allow(dead_code)] f32);
#[derive(Clone, Copy, Component)]
struct V(#[allow(dead_code)] f32);
#[derive(Component)]
struct Handle(#[allow(dead_code)] Box<u32>); // left out of the copy

#[test]
fn copying_again_allocates_nothing() {
    let mut world = World::new();
    for i in 0..2000 {
        let e = world.spawn((P(i as f32),));
        if i % 2 == 0 {
            world.insert(e, V(1.0));
        }
        if i % 5 == 0 {
            world.insert(e, Handle(Box::new(i)));
        }
    }
    let handle = world.component_id::<Handle>().unwrap();
    let mut copy = WorldCopy::new();
    world.copy_into(&mut copy, |id| id != handle).unwrap();
    // Values change, entities come and go: the same churn every round, so
    // after the first rounds the copy has room for all of it.
    let churn = |world: &mut World| {
        world.query::<&mut P>().for_each(|p| p.0 += 1.0);
        let gone: Vec<Entity> = world.query::<Entity>().iter().take(10).collect();
        for e in gone {
            world.despawn(e);
        }
        for i in 0..10 {
            world.spawn((P(i as f32), V(2.0)));
        }
    };
    for _ in 0..3 {
        churn(&mut world);
        world.copy_into(&mut copy, |id| id != handle).unwrap();
    }
    churn(&mut world);
    let n = allocations_in(|| world.copy_into(&mut copy, |id| id != handle).unwrap());
    assert_eq!(n, 0, "a warm copy allocated {n} times");
    assert_eq!(copy.world().len(), world.len());
}
