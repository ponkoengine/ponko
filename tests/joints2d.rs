//! 2D joints: what each kind holds, where it holds without being told, and
//! that they save, load and end with their bodies.
#![cfg(feature = "physics")]

#[path = "../examples/joints2d.rs"]
mod example;

use ponko::d2::{Collider, Joint, RigidBody, Transform, Velocity};
use ponko::prelude::*;

const GRAVITY: Vec2 = Vec2::new(0.0, 980.0);

fn body(ctx: &mut Ctx, at: Vec2, rigid: RigidBody) -> Entity {
    ctx.world
        .spawn((Transform::at(at), rigid, Collider::rect(vec2(20.0, 20.0))))
}

/// A fixed body at the origin and a dynamic one at `at`, joined and stepped.
fn run(gravity: Vec2, ticks: u64, at: Vec2, joint: impl Fn(Entity, Entity) -> Joint) -> (World, Entity, Entity) {
    let mut ids = None;
    let world = Game::new("joints", 1, 1)
        .physics(gravity)
        .run_headless_with(ticks, |ctx| {
            let post = body(ctx, Vec2::ZERO, RigidBody::fixed());
            let e = body(ctx, at, RigidBody::dynamic());
            ids = Some((e, ctx.world.spawn((joint(post, e),))));
        });
    let (e, joint) = ids.unwrap();
    (world, e, joint)
}

fn at(world: &World, e: Entity) -> Transform {
    *world.get::<Transform>(e).unwrap()
}

#[test]
fn each_kind_holds_what_it_says() {
    // Fixed: as they are when it starts to hold.
    let (world, e, _) = run(GRAVITY, 120, vec2(60.0, 0.0), Joint::fixed);
    assert!(at(&world, e).position.distance(vec2(60.0, 0.0)) < 1.0);

    // A hinge at the post swings down on its circle and stops at the limit.
    let (world, e, _) = run(GRAVITY, 200, vec2(60.0, 0.0), |a, b| {
        Joint::hinge(a, b)
            .anchors(Vec2::ZERO, vec2(-60.0, 0.0))
            .limits(-0.5, 0.5)
    });
    let t = at(&world, e);
    assert!((t.position.length() - 60.0).abs() < 1.0, "{t:?}");
    assert!((t.rotation - 0.5).abs() < 0.03, "{t:?}");

    // A slider along Y falls to its limit, and nowhere else.
    let (world, e, _) = run(GRAVITY, 120, vec2(60.0, 0.0), |a, b| {
        Joint::slider(a, b).axis(Vec2::Y).limits(0.0, 40.0)
    });
    assert!(at(&world, e).position.distance(vec2(60.0, 40.0)) < 1.0);

    // A rod keeps its length while it swings; a rope only its longest.
    for ticks in [20, 45, 120, 600] {
        let (world, e, _) = run(GRAVITY, ticks, vec2(60.0, 0.0), Joint::distance);
        let far = at(&world, e).position.length();
        assert!((far - 60.0).abs() < 1.5, "after {ticks} ticks: {far}");
    }
    let (world, e, _) = run(GRAVITY, 5, vec2(0.0, 20.0), |a, b| Joint::rope(a, b, 60.0));
    assert!(at(&world, e).position.y < 45.0, "a slack rope lets it fall");
    let (world, e, _) = run(GRAVITY, 120, vec2(0.0, 20.0), |a, b| Joint::rope(a, b, 60.0));
    assert!((at(&world, e).position.y - 60.0).abs() < 1.5);

    // The least distance holds too: gravity pushes it at the post.
    let (world, e, _) = run(GRAVITY, 120, vec2(0.0, -80.0), |a, b| {
        Joint::distance(a, b).limits(50.0, 100.0)
    });
    let far = at(&world, e).position.length();
    assert!((49.0..101.0).contains(&far), "{far}");
}

#[test]
fn motors_and_springs_drive_the_free_axis() {
    let (world, e, _) = run(GRAVITY, 60, vec2(0.0, 60.0), |a, b| Joint::hinge(a, b).motor(5.0));
    let spin = world.get::<Velocity>(e).unwrap().angular;
    assert!((spin - 5.0).abs() < 0.1, "{spin}");
    assert!(
        at(&world, e).position.distance(vec2(0.0, 60.0)) < 1.0,
        "held at its own middle, like a wheel"
    );
    let (world, e, _) = run(Vec2::ZERO, 300, vec2(0.0, 60.0), |a, b| {
        Joint::distance(a, b).limits(90.0, 90.0).spring(100.0, 20.0)
    });
    assert!((at(&world, e).position.y - 90.0).abs() < 1.0);
}

#[test]
fn a_joint_holds_where_its_entity_is_and_remembers_it() {
    let mut ids = None;
    let world = Game::new("joints", 1, 1).physics(GRAVITY).run_headless_with(90, |ctx| {
        let post = body(ctx, Vec2::ZERO, RigidBody::fixed());
        let door = body(ctx, vec2(50.0, 0.0), RigidBody::dynamic());
        let hinge = (Joint::hinge(post, door), Transform::at(vec2(10.0, 0.0)));
        ids = Some((door, ctx.world.spawn(hinge)));
    });
    let (door, joint) = ids.unwrap();
    let far = at(&world, door).position.distance(vec2(10.0, 0.0));
    assert!((far - 40.0).abs() < 1.0, "{far}");
    let joint = world.get::<Joint>(joint).unwrap();
    assert_eq!(joint.frame_a.unwrap().position, vec2(10.0, 0.0));
    assert_eq!(joint.frame_b.unwrap().position, vec2(-40.0, 0.0));
}

#[test]
fn joints_save_load_and_end_with_their_bodies() {
    let mut ids = None;
    Game::new("joints", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            // A level may leave out all but the bodies.
            2 => {
                let json = ctx.world.save().unwrap();
                ctx.world.load(&json).unwrap();
            }
            10 => {
                assert_eq!(ctx.physics.joint_count(), 1);
                let (e, _) = ctx
                    .world
                    .query::<(Entity, &RigidBody)>()
                    .iter()
                    .find(|(_, b)| b.kind == BodyKind::Dynamic)
                    .unwrap();
                assert!(
                    ctx.world
                        .get::<Transform>(e)
                        .unwrap()
                        .position
                        .distance(vec2(60.0, 0.0))
                        < 1.0
                );
                ctx.world.despawn(e);
            }
            12 => assert_eq!(ctx.physics.joint_count(), 0),
            _ => {}
        })
        .run_headless_with(13, |ctx| {
            let post = body(ctx, Vec2::ZERO, RigidBody::fixed());
            let e = body(ctx, vec2(60.0, 0.0), RigidBody::dynamic());
            ids = Some(ctx.world.spawn((Joint::fixed(post, e),)));
        });
}

/// The example, headless: the cart drives over the bridge and through the
/// flap. `LOOK=folder` also saves pictures of it (needs a GPU).
#[test]
fn the_example_cart_crosses_the_bridge() {
    let look = std::env::var("LOOK").ok();
    let (drawn, folder) = (look.is_some(), look.unwrap_or_default());
    let mut world = example::game()
        .draw_offscreen(drawn)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if tick == 60 {
                ctx.input.feed(ponko::actions::InputEvent::Key(Key::D, true));
            }
            if drawn && tick % 60 == 30 {
                ctx.gfx.save_screenshot(format!("{folder}/joints2d-{tick:03}.png"));
            }
        })
        .run_headless(480);
    let furthest = (world.query::<(&Transform, &d2::Sprite)>().iter())
        .filter(|(_, s)| s.color == Color::WHITE)
        .map(|(t, _)| t.position)
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    assert!(furthest.x > 1000.0 && furthest.y < 500.0, "the wheel is at {furthest}");
}
