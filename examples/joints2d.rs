//! 2D joints: a cart with motors in its wheels crosses a rope bridge, pushes
//! through a flap door and rides a lift, past a swing and a wrecking ball.
//!
//!   `cargo run --release --example joints2d --features physics`
//!
//! Keys: A and D drive the cart, R starts over, Escape quits.

use ponko::camera::CameraTarget;
use ponko::d2::{Collider, FollowCamera, Joint, RigidBody, Transform};
use ponko::prelude::*;

const GROUND: Color = Color::hex(0x4a5568);
const WOOD: Color = Color::hex(0xb7791f);
const ROPE: Color = Color::hex(0xd6bc8a);
const RED: Color = Color::hex(0xe05d44);

/// The motors in the cart's wheels.
#[derive(Component)]
struct Motor;

/// A line drawn between the anchors of a joint.
#[derive(Component)]
struct Rope;

/// The game, before it runs.
pub fn game() -> Game {
    Game::new("2D joints", 1280, 720)
        .with_bars(Color::BLACK) // the whole picture, whatever the window's shape
        .physics(vec2(0.0, 980.0))
        .sim_system(drive)
        .system(draw_ropes)
        .system(keys)
        .setup(build)
}

/// A box or a wheel that you can see and bump into.
fn part(ctx: &mut Ctx, shape: &str, at: Vec2, size: Vec2, color: Color, body: RigidBody) -> Entity {
    let texture = ctx.gfx.load_texture(shape);
    let collider = match shape {
        "shape:circle" => Collider::circle(64.0),
        _ => Collider::rect(vec2(128.0, 128.0)),
    };
    ctx.world.spawn((
        Transform::at(at).stretched(size / 128.0),
        d2::Sprite::new(texture).with_color(color),
        body,
        collider.friction(0.9),
    ))
}

fn block(ctx: &mut Ctx, at: Vec2, size: Vec2, color: Color) -> Entity {
    part(ctx, "shape:square", at, size, color, RigidBody::dynamic())
}

fn wall(ctx: &mut Ctx, at: Vec2, size: Vec2) -> Entity {
    part(ctx, "shape:square", at, size, GROUND, RigidBody::fixed())
}

fn build(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0x1d2330));
    ctx.world
        .insert_resource(FollowCamera::default().with_bounds(Rect::new(-100.0, 0.0, 1800.0, 700.0)));
    let left = wall(ctx, vec2(150.0, 600.0), vec2(500.0, 200.0));
    let right = wall(ctx, vec2(1150.0, 600.0), vec2(700.0, 200.0));
    bridge(ctx, left, right);
    cart(ctx, vec2(120.0, 450.0));
    door(ctx);
    swing(ctx);
    lift(ctx, right);
}

// ANCHOR: bridge
/// Planks from one side to the other, each hinged to the one before it.
fn bridge(ctx: &mut Ctx, left: Entity, right: Entity) {
    const PLANKS: usize = 12;
    let (from, to) = (vec2(400.0, 506.0), vec2(800.0, 506.0));
    let step = (to - from) / PLANKS as f32;
    let mut before = left;
    for i in 0..PLANKS {
        let start = from + step * i as f32;
        let plank = block(ctx, start + step / 2.0, vec2(step.x - 2.0, 10.0), WOOD);
        ctx.world.spawn((Joint::hinge(before, plank), Transform::at(start)));
        before = plank;
    }
    ctx.world.spawn((Joint::hinge(before, right), Transform::at(to)));
}
// ANCHOR_END: bridge

// ANCHOR: cart
/// A box on two wheels. A hinge without a place holds a wheel by its middle.
fn cart(ctx: &mut Ctx, at: Vec2) {
    let cart = block(ctx, at, vec2(90.0, 24.0), RED);
    for x in [-32.0, 32.0] {
        let wheel = part(
            ctx,
            "shape:circle",
            at + vec2(x, 18.0),
            vec2(30.0, 30.0),
            Color::WHITE,
            RigidBody::dynamic(),
        );
        ctx.world.spawn((Joint::hinge(cart, wheel).motor(0.0), Motor));
    }
    ctx.world.insert(cart, CameraTarget);
}

fn drive(ctx: &mut Ctx) {
    let way = f32::from(ctx.input.key_down(Key::D)) - f32::from(ctx.input.key_down(Key::A));
    for (joint, _) in ctx.world.query::<(&mut Joint, &Motor)>().iter() {
        *joint = joint.motor(way * 20.0); // radians a second
    }
}
// ANCHOR_END: cart

// ANCHOR: door
/// A flap that hangs from a beam, opens both ways and swings shut.
fn door(ctx: &mut Ctx) {
    let beam = wall(ctx, vec2(960.0, 380.0), vec2(40.0, 20.0));
    let flap = block(ctx, vec2(960.0, 442.0), vec2(10.0, 100.0), WOOD);
    let hinge = Joint::hinge(beam, flap).limits(-1.4, 1.4).spring(20.0, 2.0);
    ctx.world.spawn((hinge, Transform::at(vec2(960.0, 392.0))));
}
// ANCHOR_END: door

// ANCHOR: swing
/// A plank on two ropes, and a heavy ball on a third.
fn swing(ctx: &mut Ctx) {
    let beam = wall(ctx, vec2(600.0, 180.0), vec2(480.0, 16.0));
    let plank = block(ctx, vec2(500.0, 340.0), vec2(120.0, 12.0), WOOD);
    for x in [-50.0, 50.0] {
        let rope = Joint::rope(beam, plank, 150.0).anchors(vec2(x - 100.0, 8.0), vec2(x, -6.0));
        ctx.world.spawn((rope, Rope));
    }
    let ball = part(
        ctx,
        "shape:circle",
        vec2(790.0, 220.0),
        vec2(50.0, 50.0),
        GROUND,
        RigidBody::dynamic(),
    );
    let rope = Joint::rope(beam, ball, 130.0).anchors(vec2(100.0, 8.0), Vec2::ZERO);
    ctx.world.spawn((rope, Rope));
}
// ANCHOR_END: swing

// ANCHOR: lift
/// A platform at the ground's edge that only slides up and down, held up by
/// a spring: it sinks under the cart.
fn lift(ctx: &mut Ctx, ground: Entity) {
    let platform = block(ctx, vec2(1585.0, 494.0), vec2(160.0, 14.0), WOOD);
    let slider = Joint::slider(ground, platform).axis(Vec2::Y).limits(-20.0, 60.0);
    ctx.world.spawn((slider.spring(80.0, 4.0),));
    wall(ctx, vec2(1700.0, 550.0), vec2(60.0, 300.0));
}
// ANCHOR_END: lift

// ANCHOR: ropes
/// A joint knows where it holds its bodies: draw the ropes there.
fn draw_ropes(ctx: &mut Ctx) {
    for (joint, _) in ctx.world.query_ref::<(&Joint, &Rope)>().iter() {
        if let Some([from, to]) = joint.ends(&ctx.world) {
            ctx.gfx.draw_line(from, to, 3.0, ROPE);
        }
    }
}
// ANCHOR_END: ropes

fn keys(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    if ctx.input.key_pressed(Key::R) {
        let all: Vec<Entity> = ctx.world.query::<Entity>().iter().collect();
        for e in all {
            ctx.world.despawn(e);
        }
        build(ctx);
    }
}

#[allow(dead_code)] // A test runs the game without a window.
fn main() {
    game().run();
}
