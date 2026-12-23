//! `Ctx::touched_by` and `Ctx::touches`: who touched whom, whatever the order
//! in the event.
#![cfg(feature = "physics")]

use ponko::d2::*;
use ponko::prelude::*;

#[derive(Component)]
struct Bullet;
#[derive(Component)]
struct Enemy;
#[derive(Component)]
struct Coin;

#[derive(Default)]
struct Seen(Vec<(Entity, Entity)>);

fn ball(ctx: &mut Ctx, x: f32) -> Entity {
    ctx.world.spawn((
        Transform::at(vec2(x, 0.0)),
        RigidBody::dynamic(),
        Collider::circle(10.0).sensor(),
    ))
}

/// A bullet over two enemies and a coin, spawned with the bullet in the middle
/// so it is `a` in one event and `b` in another.
fn setup(ctx: &mut Ctx) {
    ctx.world.insert_resource(Seen::default());
    let first = ball(ctx, -5.0);
    let bullet = ball(ctx, 0.0);
    let last = ball(ctx, 5.0);
    let coin = ball(ctx, 1.0);
    ctx.world.insert(first, Enemy);
    ctx.world.insert(last, Enemy);
    ctx.world.insert(bullet, Bullet);
    ctx.world.insert(coin, Coin);
}

fn run(system: fn(&mut Ctx)) -> World {
    Game::new("touches", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(system)
        .setup(setup)
        .run_headless(3)
}

#[test]
fn pairs_come_in_the_order_asked_for_and_each_question_sees_them_all() {
    let mut world = run(|ctx| {
        let pairs: Vec<_> = ctx.touches::<Bullet, Enemy>().collect();
        for (bullet, enemy) in ctx.touches::<Bullet, Enemy>() {
            assert!(ctx.world.has::<Bullet>(bullet) && ctx.world.has::<Enemy>(enemy));
        }
        let enemies: Vec<Entity> = pairs.iter().map(|p| p.1).collect();
        if let Some(&(bullet, _)) = pairs.first() {
            assert!(ctx.touched_by::<Enemy>(bullet).eq(enemies));
            assert_eq!(ctx.touched_by::<Coin>(bullet).count(), 1);
            assert_eq!(ctx.touches::<Enemy, Enemy>().count(), 1, "one pair, once");
        }
        ctx.world.resource_mut::<Seen>().0.extend(pairs);
    });
    assert_eq!(
        world.resource_mut::<Seen>().0.len(),
        2,
        "two enemies, over all the ticks"
    );
}

#[test]
fn an_entity_despawned_in_the_loop_is_left_out_of_the_rest() {
    let mut world = run(|ctx| {
        for (bullet, enemy) in ctx.touches::<Bullet, Enemy>() {
            ctx.world.resource_mut::<Seen>().0.push((bullet, enemy));
            ctx.world.despawn(bullet);
            // A new entity in the bullet's slot is not the bullet.
            ctx.world.spawn((Coin,));
        }
        assert_eq!(ctx.touches::<Bullet, Enemy>().count(), 0, "gone before the question");
    });
    assert_eq!(world.resource_mut::<Seen>().0.len(), 1);
    assert_eq!(world.query::<&Enemy>().count(), 2);
}
