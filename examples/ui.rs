//! Camera, shapes, text and UI in one small scene.
//!
//!   `cargo run --release --example ui`
//!
//! - Right or middle mouse drag: pan. Scroll: zoom toward the mouse.
//! - Left click in the world: drop a crab there, with a sound (not when
//!   clicking the UI).
//! - Buttons: follow the orbiting crab, reset the camera.

#[allow(unused_imports)]
use ponko::d2::*;
use ponko::prelude::*;

struct Scene {
    crab: Texture,
    plop: Sound,
    orbiter: Entity,
    follow: bool,
    dropped: usize,
}

// ANCHOR: scene
fn scene(ctx: &mut Ctx) {
    let t = ctx.time.elapsed() as f32;

    // The world: a grid of tiles, a few shapes, a crab in orbit.
    for y in 0..20 {
        for x in 0..20 {
            let shade = if (x + y) % 2 == 0 { 0.16 } else { 0.19 };
            let tile = Rect::new(x as f32 * 64.0, y as f32 * 64.0, 64.0, 64.0);
            ctx.gfx.draw_rect(tile, Color::rgb(shade, shade + 0.03, shade));
        }
    }
    let center = vec2(640.0, 640.0);
    ctx.gfx
        .draw_circle(center, 180.0, Color::hex(0x3a86ff).with_alpha(0.15));
    let orbit = center + Vec2::from_angle(t * 0.6) * 180.0;
    ctx.gfx.draw_line(center, orbit, 3.0, Color::hex(0xffbe0b));
    let &Scene { crab, orbiter, .. } = ctx.world.resource::<Scene>();
    if let Some(at) = ctx.world.get_mut::<d2::Transform>(orbiter) {
        (at.position, at.rotation) = (orbit, t); // its label comes along
    }

    if ctx.world.resource::<Scene>().follow {
        ctx.camera.look_at(orbit);
    }
    if ctx.input.mouse_pressed(MouseButton::Left) && !ctx.ui.wants_pointer() {
        let at = ctx.mouse_world();
        ctx.world.spawn((d2::Transform::at(at), Sprite::new(crab)));
        let plop = ctx.world.resource::<Scene>().plop;
        let speed = 0.8 + ctx.random().stream(0).f32() * 0.4;
        ctx.audio.play_ex(plop, SoundParams::default().with_speed(speed));
        ctx.world.resource_mut::<Scene>().dropped += 1;
    }
}
// ANCHOR_END: scene

// ANCHOR: hud
fn hud(ctx: &mut Ctx) {
    let panel = Rect::new(12.0, 12.0, 230.0, 172.0);
    ctx.immediate_ui().panel(panel);
    let mut at = panel.min + ctx.ui.immediate.style.padding;
    let (zoom, dropped) = (ctx.camera.zoom, ctx.world.resource::<Scene>().dropped);
    let lines = format!("zoom {zoom:.2}x\ncrabs dropped: {dropped}\n{:.0} FPS", ctx.time.fps());
    at.y += ctx.immediate_ui().label(at, &lines).y + 8.0;

    let follow = ctx.world.resource::<Scene>().follow;
    let label = if follow { "Stop following" } else { "Follow orbiter" };
    if ctx.immediate_ui().button(Rect::new(at.x, at.y, 210.0, 30.0), label) {
        ctx.world.resource_mut::<Scene>().follow = !follow;
    }
    at.y += 38.0;
    if ctx
        .immediate_ui()
        .button(Rect::new(at.x, at.y, 210.0, 30.0), "Reset camera")
    {
        ctx.camera.zoom = 1.0;
        ctx.camera.position = Vec2::ZERO;
        ctx.world.resource_mut::<Scene>().follow = false;
    }
}
// ANCHOR_END: hud

/// A short falling tone, made in code so the example needs no sound file.
fn plop(ctx: &mut Ctx) -> Sound {
    let rate = 44_100;
    let samples: Vec<f32> = (0..rate / 8)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let freq = 900.0 - t * 4000.0;
            (t * freq * std::f32::consts::TAU).sin() * (1.0 - t * 8.0).max(0.0) * 0.25
        })
        .collect();
    ctx.audio.create(rate, &samples)
}

fn main() {
    Game::new("Ponko: camera, shapes, text, UI", 1280, 720)
        .system(ponko::camera::camera_controls)
        .system(scene)
        .system(hud)
        .setup(|ctx| {
            let crab = ctx.gfx.load_texture("crab.png");
            let plop = plop(ctx);
            let orbiter = ctx.world.spawn((d2::Transform::default(), Sprite::new(crab)));
            let ui = &mut ctx.ui;
            ui.label(ui.world_layer(), "orbiter")
                .size(16.0)
                .color(Color::hex(0xffbe0b))
                .pin_to(orbiter, vec2(0.0, -20.0));
            ctx.world.insert_resource(Scene {
                crab,
                plop,
                orbiter,
                follow: false,
                dropped: 0,
            });
        })
        .run();
}
