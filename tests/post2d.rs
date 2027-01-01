//! Full-screen looks over a 2D world (`ctx.gfx.post2d`), drawn. Skipped where
//! there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::camera::Viewport;
use ponko::prelude::*;
use ponko::render::{ShaderKind, ShaderOutcome};

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

const SIZE: UVec2 = uvec2(121, 61);
const ORANGE: Color = Color::rgb(1.0, 0.5, 0.25);

/// An orange world with a white square of 11 pixels in its middle, and a UI
/// panel of the same orange over its left 20 pixels, after `setup`.
fn draw(setup: impl FnOnce(&mut Ctx)) -> Option<Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Looks", 1, 1).embed(&gpu, SIZE.x, SIZE.y).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
    let sprite = |color| d2::Sprite::new(white).with_color(color);
    let middle = SIZE.as_vec2() / 2.0;
    ctx.world
        .spawn((d2::Transform::at(middle).scaled(200.0), sprite(ORANGE)));
    ctx.world
        .spawn((d2::Transform::at(middle).scaled(11.0), sprite(Color::WHITE).with_z(1.0)));
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let panel = UiLayout::fixed(20.0, SIZE.y as f32);
    ctx.ui.panel(root).layout(panel).background(ORANGE).radius(0.0);
    ctx.ui.show_hud(root);
    setup(ctx);
    game.frame(0.0);
    Some(picture::picture(&game, &device, &queue))
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

#[test]
fn a_neutral_look_changes_nothing() {
    let Some(plain) = draw(|_| {}) else { return };
    let look = draw(|ctx| {
        let (width, height, pixels) = d2::Post::neutral_lut(16);
        ctx.gfx.post2d.lut = Some(ctx.gfx.create_texture(width, height, &pixels));
    });
    for (i, (a, b)) in plain.pixels.iter().zip(&look.unwrap().pixels).enumerate() {
        assert!(near(*a, *b), "pixel {i}: {a:?} became {b:?}");
    }
}

#[test]
fn the_looks_change_the_world_and_leave_the_ui() {
    let Some(plain) = draw(|_| {}) else { return };
    let (ui, world, edge) = ((10, 30), (40, 30), (118, 2));
    let at = |p: &Picture, (x, y): (u32, u32)| p.at(x, y);

    let gray = draw(|ctx| ctx.gfx.post2d.saturation = 0.0).unwrap();
    let [r, g, b, _] = at(&gray, world);
    assert!(r == g && g == b && (100..220).contains(&r), "{:?}", at(&gray, world));
    assert!(near(at(&gray, ui), at(&plain, ui)), "{:?}", at(&gray, ui));

    let both = draw(|ctx| {
        ctx.gfx.post2d.saturation = 0.0;
        ctx.gfx.post2d.include_ui = true;
    });
    let both = both.unwrap();
    assert!(near(at(&both, ui), at(&both, world)), "{:?}", at(&both, ui));

    let dark = draw(|ctx| ctx.gfx.post2d.vignette = 1.0).unwrap();
    assert!(at(&dark, edge)[0] < at(&plain, edge)[0] / 2, "{:?}", at(&dark, edge));
    assert!(near(at(&dark, (60, 30)), [255; 4]), "{:?}", dark.middle());

    // The white square glows onto what is beside it, and not far away.
    let glow = draw(|ctx| ctx.gfx.post2d.bloom = 1.0).unwrap();
    assert!(
        at(&glow, (68, 30))[2] > at(&plain, (68, 30))[2] + 10,
        "{:?}",
        at(&glow, (68, 30))
    );
}

#[test]
fn an_effect_reads_the_picture_the_world_and_its_settings() {
    // Red where the world's x is past params[0].x, else the picture mirrored.
    let source = "fn effect(p: Pixel) -> vec4<f32> {
        if p.world.x > material.params[0].x { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }
        return screen_color(vec2<f32>(p.uv.x, 1.0 - p.uv.y));
    }";
    let shown = draw(|ctx| {
        let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
        let mark = d2::Transform::at(vec2(40.0, 2.0)).scaled(4.0);
        ctx.world.spawn((mark, d2::Sprite::new(white).with_z(2.0)));
        let effect = ctx.gfx.create_effect2d("mirror.wgsl", source);
        ctx.gfx.post2d.effects = vec![d2::ScreenEffect::new(effect).with_param(0, [100.0, 0.0, 0.0, 0.0])];
    });
    let Some(shown) = shown else { return };
    assert!(near(shown.at(110, 30), [255, 0, 0, 255]), "{:?}", shown.at(110, 30));
    assert!(near(shown.at(40, 59), [255; 4]), "mirrored: {:?}", shown.at(40, 59));
    assert!(!near(shown.at(40, 2), [255; 4]), "{:?}", shown.at(40, 2));
}

#[test]
fn an_effect_has_the_world_of_a_minimap_in_the_minimap() {
    // Blue far away, where only the small camera looks.
    let source = "fn effect(p: Pixel) -> vec4<f32> {
        if p.world.x > 4000.0 { return vec4<f32>(0.0, 0.0, 1.0, 1.0); }
        return p.color;
    }";
    let shown = draw(|ctx| {
        let mut small = ctx.camera;
        small.rect = Viewport::new(0.5, 0.0, 0.5, 0.5);
        small.look_at(vec2(5000.0, 0.0));
        ctx.views2d.push(d2::View::new(small).with_clear(Color::BLACK));
        let effect = ctx.gfx.create_effect2d("far.wgsl", source);
        ctx.gfx.post2d.effects = vec![d2::ScreenEffect::new(effect)];
    });
    let Some(shown) = shown else { return };
    assert!(near(shown.at(90, 15), [0, 0, 255, 255]), "{:?}", shown.at(90, 15));
    assert!(near(shown.at(60, 32), [255; 4]), "{:?}", shown.at(60, 32));
}

#[test]
fn a_broken_effect_says_the_line() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let broken = "// wobbles\nfn effect(p: Pixel) -> vec4<f32> {\n    return p.uv;\n}\n";
        let error = ctx.gfx.try_create_effect2d("wobble.wgsl", broken).unwrap_err();
        assert!(error.message().starts_with("wobble.wgsl:3:"), "{error}");
        let status = &ctx.gfx.shader_status()[0];
        assert_eq!(
            (status.kind, status.outcome),
            (ShaderKind::Effect2D, ShaderOutcome::Failed)
        );
        let effect = ctx
            .gfx
            .create_effect2d("fine.wgsl", "fn effect(p: Pixel) -> vec4<f32> { return p.color; }");
        assert_eq!(ctx.live_counts().effects2d, 1);
        ctx.free(effect);
        assert_eq!(ctx.live_counts().effects2d, 0);
    });
}
