//! What shows only inside, or only outside, another sprite, drawn. Skipped
//! where there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]
#![allow(clippy::field_reassign_with_default, reason = "non-exhaustive settings")]

use ponko::prelude::*;
use ponko::tilemap::TileMap;

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

/// The background, and what the masked things are.
const BACK: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];

/// 120 x 80 blue pixels after `setup`, which gets a white texture of one
/// pixel.
fn draw(setup: impl FnOnce(&mut Ctx, Texture)) -> Option<Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Masks", 1, 1).embed(&gpu, 120, 80).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLUE);
    let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
    setup(ctx, white);
    game.frame(0.0);
    game.frame(0.02);
    Some(picture::picture(&game, &device, &queue))
}

fn at(x: f32, y: f32, w: f32, h: f32) -> d2::Transform {
    d2::Transform::at(vec2(x, y)).stretched(vec2(w, h))
}

/// Everything, as large as the window.
fn all(ctx: &mut Ctx, white: Texture) -> Entity {
    ctx.world.spawn((at(60.0, 40.0, 200.0, 200.0), d2::Sprite::new(white)))
}

#[track_caller]
fn shows(shown: &Picture, white: &[(u32, u32)], back: &[(u32, u32)]) {
    for &(x, y) in white {
        assert_eq!(shown.at(x, y), WHITE, "at {x}, {y}");
    }
    for &(x, y) in back {
        assert_eq!(shown.at(x, y), BACK, "at {x}, {y}");
    }
}

#[test]
fn a_sprite_shows_only_inside_or_outside_a_mask_that_is_turned_and_stretched() {
    // 40 x 10, turned a quarter: 10 wide and 40 high.
    let hole = |ctx: &mut Ctx, white| {
        let place = at(60.0, 40.0, 40.0, 10.0).rotated(std::f32::consts::FRAC_PI_2);
        ctx.world.spawn((place, d2::Sprite::new(white), d2::SpriteMask::new()))
    };
    let inside = draw(|ctx, white| {
        let (hole, all) = (hole(ctx, white), all(ctx, white));
        ctx.world.insert(all, d2::MaskedBy::new(hole));
    });
    let Some(inside) = inside else { return };
    shows(
        &inside,
        &[(60, 40), (56, 24), (63, 57)],
        &[(50, 40), (70, 40), (60, 17), (60, 63)],
    );
    let outside = draw(|ctx, white| {
        let (hole, all) = (hole(ctx, white), all(ctx, white));
        ctx.world.insert(all, d2::MaskedBy::outside(hole));
    });
    let outside = outside.unwrap();
    shows(
        &outside,
        &[(50, 40), (70, 40), (60, 17), (60, 63)],
        &[(60, 40), (56, 24), (63, 57)],
    );
}

#[test]
fn a_masks_picture_counts_by_its_alpha() {
    // Three pixels: solid, half, nothing; each 20 wide.
    let half = |cutoff: Option<f32>| {
        draw(move |ctx, white| {
            let pixels = [[255, 0, 0, 255], [0, 0, 0, 128], [255, 255, 255, 0]].concat();
            let strip = ctx.gfx.create_texture(3, 1, &pixels);
            ctx.gfx.set_texture_filter(strip, TextureFilter::Nearest);
            let mask = cutoff.map_or(d2::SpriteMask::new(), |c| d2::SpriteMask::new().hard(c));
            let hole = ctx
                .world
                .spawn((at(60.0, 40.0, 20.0, 40.0), d2::Sprite::new(strip), mask));
            let all = all(ctx, white);
            ctx.world.insert(all, d2::MaskedBy::new(hole));
        })
    };
    let Some(soft) = half(None) else { return };
    shows(&soft, &[(40, 40)], &[(80, 40), (20, 40), (100, 40)]);
    let [r, g, b, _] = soft.at(60, 40);
    assert!(
        r == g && (150..220).contains(&r) && b == 255,
        "half: {:?}",
        soft.at(60, 40)
    );
    shows(&half(Some(0.4)).unwrap(), &[(40, 40), (60, 40)], &[(80, 40)]);
    shows(&half(Some(0.6)).unwrap(), &[(40, 40)], &[(60, 40), (80, 40)]);
}

#[test]
fn masks_in_masks_and_what_hangs_from_something_masked() {
    let shown = draw(|ctx, white| {
        let sprite = d2::Sprite::new(white);
        // Left half, and in that the upper half.
        let left = ctx
            .world
            .spawn((at(30.0, 40.0, 60.0, 80.0), sprite, d2::SpriteMask::new()));
        let upper = ctx.world.spawn((
            at(60.0, 20.0, 120.0, 40.0),
            sprite,
            d2::SpriteMask::new(),
            d2::MaskedBy::new(left),
        ));
        // The parent draws nothing; its child is masked with it.
        let parent = ctx.world.spawn((d2::Transform::default(), d2::MaskedBy::new(upper)));
        let child = all(ctx, white);
        ctx.world.set_parent(child, parent).unwrap();
    });
    let Some(shown) = shown else { return };
    shows(&shown, &[(10, 10), (50, 30)], &[(70, 10), (10, 50), (70, 50)]);
}

#[test]
fn tilemaps_and_particles_are_masked_and_a_gone_mask_hides_nothing() {
    let world = |gone: bool| {
        draw(move |ctx, white| {
            let hole = ctx.world.spawn((
                at(30.0, 40.0, 60.0, 80.0),
                d2::Sprite::new(white),
                d2::SpriteMask::new(),
            ));
            // The upper half is tiles, the lower one particle.
            let tile = ctx.gfx.create_texture(10, 10, &[255; 400]);
            let mut map = TileMap::new(SpriteSheet::new(tile, 10, 10), 12, 4);
            for (x, y) in (0..4).flat_map(|y| (0..12).map(move |x| (x, y))) {
                map.set(x, y, Some(0));
            }
            ctx.world
                .spawn((d2::Transform::default(), map, d2::MaskedBy::new(hole)));
            let mut settings = d2::ParticleSettings::default();
            settings.texture = Some(white);
            settings.rate = 0.0;
            settings.burst = 1;
            settings.lifetime = (100.0, 100.0);
            settings.speed = (0.0, 0.0);
            settings.size = (30.0, 30.0);
            settings.gravity = Vec2::ZERO;
            ctx.world.spawn((
                d2::Transform::at(vec2(60.0, 60.0)),
                d2::ParticleEmitter::new(settings),
                d2::MaskedBy::new(hole),
            ));
            if gone {
                ctx.world.despawn(hole);
            }
        })
    };
    let Some(shown) = world(false) else { return };
    shows(
        &shown,
        &[(10, 10), (50, 30), (52, 60)],
        &[(70, 10), (110, 30), (68, 60)],
    );
    shows(&world(true).unwrap(), &[(10, 10), (70, 10), (110, 30), (68, 60)], &[]);
}

#[test]
fn a_ui_node_and_all_in_it_shows_only_inside_its_mask() {
    let shown = draw(|ctx, white| {
        // A picture that is see-through in its right half.
        let half = ctx.gfx.create_texture(2, 1, &[255, 255, 255, 255, 0, 0, 0, 0]);
        ctx.gfx.set_texture_filter(half, TextureFilter::Nearest);
        let root = ctx.ui.root().layout(UiLayout::fill()).id();
        let frame = ctx
            .ui
            .panel(root)
            .layout(UiLayout::fixed(80.0, 80.0))
            .background(Color::WHITE)
            .radius(0.0)
            .mask(half)
            .id();
        ctx.ui.image(frame, white).layout(UiLayout::fixed(60.0, 60.0));
        ctx.ui.show_hud(root);
    });
    let Some(shown) = shown else { return };
    shows(&shown, &[(10, 10), (38, 70)], &[(42, 10), (55, 30), (100, 40)]);
}

#[test]
fn a_text_shows_only_inside_a_mask() {
    // Letters across the whole picture, a hole over its left half.
    let letters = |masked: bool| {
        let shown = draw(move |ctx, white| {
            let hole = (
                at(30.0, 40.0, 60.0, 80.0),
                d2::Sprite::new(white),
                d2::SpriteMask::new(),
            );
            let hole = ctx.world.spawn(hole);
            let text = d2::Text::new("MMMMMM").with_size(40.0);
            let text = ctx.world.spawn((d2::Transform::at(vec2(60.0, 40.0)), text));
            if masked {
                ctx.world.insert(text, d2::MaskedBy::new(hole));
            }
        })?;
        let count = |from: u32| {
            let all = (from..from + 58).flat_map(|x| (0..80).map(move |y| (x, y)));
            all.filter(|&(x, y)| shown.at(x, y) != BACK).count()
        };
        Some((count(0), count(62)))
    };
    let Some((left, right)) = letters(false) else { return };
    assert!(left > 200 && right > 200, "{left} {right}");
    let (inside, outside) = letters(true).unwrap();
    assert_eq!((inside, outside), (left, 0));
}
