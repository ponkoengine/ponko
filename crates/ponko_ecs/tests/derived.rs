//! Derived entities: `World::spawn_derived`. The worlds compared here are
//! two peers of one simulation, of which one has derived entities.

use ponko_ecs::{ArrangementError, Component, Entity, World, WorldSnapshot};

#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct A(i32);
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct B(i32);
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct C(i32);
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct D(i32);
#[derive(Component, Clone, Debug, PartialEq)]
struct Tile(String);

fn tile(world: &mut World, i: i32) -> Entity {
    world.spawn_derived((A(i), Tile(format!("tile {i}"))))
}

type Row = (Entity, Option<A>, Option<B>, Option<C>, Option<D>);

/// The simulation's entities in the order queries visit them.
fn visit(world: &mut World) -> Vec<Row> {
    let mut query = world.query::<(Entity, Option<&A>, Option<&B>, Option<&C>, Option<&D>)>();
    let all = query.iter();
    all.filter(|(e, ..)| !e.is_derived())
        .map(|(e, a, b, c, d)| (e, a.copied(), b.copied(), c.copied(), d.copied()))
        .collect()
}

/// Some ticks of a simulation: spawns, directly and through commands,
/// despawns, and components that come and go. The ids it got.
fn simulate(world: &mut World, seed: i32) -> Vec<Entity> {
    let mut made = Vec::new();
    for i in seed..seed + 60 {
        let e = world.spawn((A(i),));
        made.push(e);
        let mut commands = world.commands();
        made.push(commands.spawn((B(i), C(i))));
        world.apply(&mut commands);
        if i % 2 == 0 {
            world.insert(e, C(i));
        }
        if i % 3 == 0 {
            world.insert(e, D(i));
        }
        if i % 4 != 0 {
            world.despawn(made[(i as usize * 7) % made.len()]);
        }
        if i % 5 == 0 {
            world.remove::<A>(e);
        }
        world.return_idle_ids();
    }
    made
}

#[test]
fn derived_entities_change_no_id_and_no_order() {
    let (mut with, mut without) = (World::new(), World::new());
    let mut tiles: Vec<Entity> = Vec::new();
    for round in 0..6 {
        // Ground comes and goes, on one of them.
        for i in 0..round {
            tiles.push(tile(&mut with, i));
            with.spawn_derived((B(i),));
        }
        if round % 2 == 1 {
            assert!(with.despawn(tiles.remove(0)));
        }
        assert_eq!(simulate(&mut with, round * 60), simulate(&mut without, round * 60));
        assert_eq!(visit(&mut with), visit(&mut without), "round {round}");
    }
    assert!(tiles.iter().all(|&t| t.is_derived() && with.is_alive(t)));
    assert!(visit(&mut with).iter().all(|(e, ..)| !e.is_derived()));
    let last = tiles.len() - 1;
    assert!(with.get::<Tile>(tiles[last]).is_some());
}

#[test]
fn a_dead_derived_handle_stays_dead() {
    let mut world = World::new();
    let old = tile(&mut world, 1);
    assert_eq!((world.len(), world.entity_slots()), (1, old.index() as usize + 1));
    assert!(world.despawn(old) && !world.despawn(old));
    let new = tile(&mut world, 2);
    assert_eq!(new.index(), old.index());
    assert!(world.is_alive(new) && !world.is_alive(old));
    assert!(!world.spawn_at(old, (A(0),)));
    world.clear();
    assert!(world.is_empty() && !world.is_alive(new));
}

#[test]
fn a_snapshot_brings_derived_entities_back() {
    let mut world = World::new();
    let hero = world.spawn((A(1),));
    let (gone, kept) = (tile(&mut world, 1), tile(&mut world, 2));
    let mut before = WorldSnapshot::new();
    world.save_snapshot(&mut before).unwrap();
    let first = simulate(&mut world, 5);
    world.despawn(gone);
    world.get_mut::<Tile>(kept).unwrap().0.push('!');
    let later = tile(&mut world, 3);
    world.restore_snapshot(&before).unwrap();
    assert_eq!(world.get::<Tile>(gone).unwrap().0, "tile 1");
    assert_eq!(world.get::<Tile>(kept).unwrap().0, "tile 2");
    assert!(world.is_alive(hero) && world.len() == 3);
    // Not made again: the simulation goes on alike without them.
    world.despawn(gone);
    assert_eq!(simulate(&mut world, 5), first);
    assert_eq!(world.get::<Tile>(later), None);
}

#[test]
fn an_arrangement_leaves_them_out_and_keeps_the_ones_here() {
    let (mut host, mut joiner) = (World::new(), World::new());
    // Archetypes of derived entities before, between and after the others.
    tile(&mut host, 0);
    simulate(&mut host, 0);
    host.spawn_derived((Tile("alone".into()),));
    simulate(&mut host, 60);
    let mut bytes = Vec::new();
    host.save_arrangement(&mut bytes);
    // The joiner has the values, never heard of `Tile`, and has ground of
    // its own by now.
    let mine = joiner.spawn_derived((D(-1),));
    for (e, a, b, c, d) in visit(&mut host).into_iter().rev() {
        joiner.spawn_at(e, (D(0),));
        joiner.remove::<D>(e);
        a.map(|v| joiner.insert(e, v));
        b.map(|v| joiner.insert(e, v));
        c.map(|v| joiner.insert(e, v));
        d.map(|v| joiner.insert(e, v));
    }
    joiner.restore_arrangement(&bytes).unwrap();
    assert_eq!(joiner.get::<D>(mine), Some(&D(-1)));
    for round in 2..5 {
        tile(&mut host, round);
        assert_eq!(simulate(&mut joiner, round * 60), simulate(&mut host, round * 60));
        assert_eq!(visit(&mut joiner), visit(&mut host), "round {round}");
    }
    assert!(joiner.despawn(mine));
    // Another world's arrangement still doesn't fit.
    let stranger = joiner.spawn((A(1),));
    joiner.spawn((A(2),));
    joiner.despawn(stranger);
    assert!(matches!(
        joiner.restore_arrangement(&bytes),
        Err(ArrangementError::UnknownEntity { .. } | ArrangementError::OtherComponents { .. })
    ));
}

#[test]
#[cfg_attr(miri, ignore = "hundreds of thousands of entities")]
fn a_big_world_steps_over_the_ids_of_derived_entities() {
    let mut world = World::new();
    let mine = tile(&mut world, 1);
    let first = mine.index();
    world.spawn_batch((0..first as i32 + 300).map(|i| (A(i),)));
    let mut commands = world.commands();
    let e = commands.spawn((B(1),));
    world.apply(&mut commands);
    assert!(!e.is_derived() && world.has::<B>(e));
    assert_eq!(world.len(), first as usize + 302);
    let derived = world.query::<Entity>().iter().filter(|e| e.is_derived()).count();
    assert_eq!(derived, 1);
    assert_eq!(world.get::<Tile>(mine).unwrap().0, "tile 1");

    // One id far up, as a save may hold it: those below are free, but for
    // the derived ones'.
    let mut loaded = World::new();
    assert!(loaded.spawn_at(Entity::from_bits(200_000), (A(0),)));
    loaded.spawn_batch((0..200_000 - 98_304).map(|i| (A(i),)));
    assert!(loaded.query::<Entity>().iter().all(|e| !e.is_derived()));
    assert_eq!(loaded.entity_slots(), 200_001);
    let mut bytes = Vec::new();
    loaded.save_arrangement(&mut bytes);
    loaded.restore_arrangement(&bytes).unwrap();
}
