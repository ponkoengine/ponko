//! Full-screen looks in 2D: a glow, dark corners, other colors, an old
//! television, and an effect of the game's own over a small night scene.
//!
//! Run with: `cargo run --example looks2d`
//!
//! - 1 glow, 2 dark corners, 3 color table, 4 gray, 5 old television
//! - Click: a shock wave (`assets/shaders/shock.wgsl`; edit it while it runs)
//! - U: the text gets the look too
//! - Escape: quit

use ponko::prelude::*;
use ponko::render::BlendMode;

/// A disc: `soft` fades out to its edge.
fn disc(ctx: &mut Ctx, size: u32, soft: bool) -> Texture {
    let middle = Vec2::splat(size as f32 / 2.0);
    let pixels: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let at = vec2((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
            let left = 1.0 - at.distance(middle) / middle.x;
            let a = if soft {
                left.max(0.0).powi(2)
            } else {
                (left * middle.x).clamp(0.0, 1.0)
            };
            [255, 255, 255, (a * 255.0) as u8]
        })
        .collect();
    ctx.gfx.create_texture(size, size, &pixels)
}

/// A color table like an evening: shadows go blue, lights warm.
fn evening(ctx: &mut Ctx) -> Texture {
    let (width, height, mut pixels) = d2::Post::neutral_lut(16);
    for p in pixels.as_chunks_mut::<4>().0 {
        let [r, g, b, _] = p.map(|c| f32::from(c) / 255.0);
        let light = r * 0.3 + g * 0.59 + b * 0.11;
        let to = [light * 1.25, light * 0.8 + 0.02, (1.0 - light) * 0.35 + b * 0.5];
        for (c, (own, to)) in p.iter_mut().zip([r, g, b].into_iter().zip(to)) {
            *c = ((own * 0.45 + to * 0.55).clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    ctx.gfx.create_texture(width, height, &pixels)
}

fn scene(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0x171A33));
    let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
    let (round, soft) = (disc(ctx, 64, false), disc(ctx, 64, true));
    let mut block = |min: Vec2, size: Vec2, color: u32, z: f32| {
        let at = d2::Transform {
            scale: size,
            ..d2::Transform::at(min + size / 2.0)
        };
        let sprite = d2::Sprite::new(white).with_color(Color::hex(color)).with_z(z);
        ctx.world.spawn((at, sprite));
    };
    // Houses with lit windows, and the street.
    for (i, height) in [210.0, 300.0, 170.0, 260.0, 340.0, 200.0, 280.0]
        .into_iter()
        .enumerate()
    {
        let left = i as f32 * 130.0 - 40.0;
        block(
            vec2(left, 480.0 - height),
            vec2(118.0, height),
            [0x2A2F55, 0x343A66][i % 2],
            0.0,
        );
        for n in 0..(height as usize / 45) * 3 {
            if (n * 7 + i * 5) % 4 < 2 {
                let at = vec2(
                    left + 16.0 + (n % 3) as f32 * 34.0,
                    498.0 - height + (n / 3) as f32 * 44.0,
                );
                block(at, vec2(18.0, 24.0), [0xFFD98A, 0xFFF3C4][(n + i) % 2], 1.0);
            }
        }
    }
    block(vec2(0.0, 480.0), vec2(800.0, 120.0), 0x20233F, 0.0);
    // A neon sign: bright, over a soft glow of its own color.
    for (x, color) in [(250.0, 0xFF4FA3), (400.0, 0x46E6FF), (550.0, 0x9CFF57)] {
        let color = Color::hex(color);
        let sprite = |t| d2::Sprite::new(t).with_color(color).with_z(3.0);
        ctx.world.spawn((
            d2::Transform::at(vec2(x, 380.0)).scaled(1.4),
            sprite(round),
            BlendMode::Additive,
        ));
        ctx.world.spawn((
            d2::Transform::at(vec2(x, 380.0)).scaled(0.9),
            sprite(round),
            BlendMode::Additive,
        ));
        ctx.world
            .spawn((d2::Transform::at(vec2(x, 470.0)).scaled(2.5), sprite(soft).with_z(2.0)));
    }
}

fn main() {
    Game::new("Ponko: full-screen looks in 2D", 800, 600)
        .with_bars(Color::BLACK) // the whole picture, whatever the window's shape
        .setup(|ctx| {
            scene(ctx);
            let evening = evening(ctx);
            let shock = ctx.gfx.load_effect2d("shaders/shock.wgsl");
            let values = ctx.gfx.shader_values(shock).clone();
            ctx.gfx.post2d.bloom = 0.7;
            let mut wave: Option<(Vec2, f32)> = None;
            move |ctx: &mut Ctx| {
                let key = |key| ctx.input.key_pressed(key);
                let clicked = ctx.input.mouse_pressed(MouseButton::Left);
                let mouse = ctx.mouse_world();
                let look = &mut ctx.gfx.post2d;
                if key(Key::Num1) {
                    look.bloom = 0.7 - look.bloom;
                }
                if key(Key::Num2) {
                    look.vignette = 0.6 - look.vignette;
                }
                if key(Key::Num3) {
                    look.lut = look.lut.is_none().then_some(evening);
                }
                if key(Key::Num4) {
                    look.saturation = 1.0 - look.saturation;
                }
                if key(Key::Num5) {
                    look.crt = look.crt.is_none().then(d2::Crt::default);
                }
                if key(Key::U) {
                    look.include_ui = !look.include_ui;
                }
                if clicked {
                    wave = Some((mouse, 0.0));
                }
                look.effects.clear();
                if let Some((at, age)) = &mut wave {
                    *age += ctx.time.frame_dt();
                    let strength = 24.0 * (1.0 - *age / 0.8);
                    let mut effect = d2::ScreenEffect::new(shock);
                    effect.params = values.numbers(&[
                        ("center", (*at).into()),
                        ("radius", (*age * 700.0).into()),
                        ("push", strength.into()),
                    ]);
                    look.effects.push(effect);
                    if *age > 0.8 {
                        wave = None;
                        look.effects.clear();
                    }
                }
                let line = "1 glow   2 corners   3 evening   4 gray\n5 television   U text too   click: shock wave";
                ctx.gfx.draw_text(line, vec2(24.0, 24.0), 18.0, Color::WHITE);
                if ctx.input.key_pressed(Key::Escape) {
                    ctx.quit();
                }
            }
        })
        .run();
}
