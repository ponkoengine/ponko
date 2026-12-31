//! Sprites and UI images of any size from one picture, drawn. Skipped where
//! there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::assets::MemorySource;
use ponko::prelude::*;

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A sheet of 32 x 16: on the left a frame with a red border 2 pixels wide
/// and a middle of green and blue stripes 6 wide each; the right is white, so
/// that anything read across the edge shows.
fn sheet() -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(32, 16, |x, y| {
        image::Rgba(match (x, y) {
            (16.., _) => [255; 4],
            (2..=13, 2..=13) if x < 8 => GREEN,
            (2..=13, 2..=13) => BLUE,
            _ => RED,
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// 240 x 96 pixels after `setup`, which gets the sheet's texture.
fn draw(smooth: bool, setup: impl FnOnce(&mut Ctx, Texture)) -> Option<Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Slices", 1, 1).embed(&gpu, 240, 96).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    ctx.assets
        .add_source(MemorySource::new("art").with("sheet.png", sheet()));
    let texture = ctx.gfx.load_texture("sheet.png");
    let filter = if smooth {
        TextureFilter::Linear
    } else {
        TextureFilter::Nearest
    };
    ctx.gfx.set_texture_filter(texture, filter);
    setup(ctx, texture);
    game.frame(0.0);
    Some(picture::picture(&game, &device, &queue))
}

fn frame(texture: Texture) -> d2::Sprite {
    d2::Sprite::new(texture)
        .with_region(Rect::new(0.0, 0.0, 16.0, 16.0))
        .with_pivot(Vec2::ZERO)
}

#[test]
fn a_slice_of_a_sheet_repeats_without_seams_at_whole_zooms() {
    for smooth in [false, true] {
        // 60 x 24 pixels of the picture, drawn four times as large.
        let slice = d2::SpriteSlice::new(vec2(60.0, 24.0)).border(2.0).repeat();
        let Some(shown) = draw(smooth, |ctx, texture| {
            ctx.world
                .spawn((d2::Transform::at(Vec2::ZERO).scaled(4.0), frame(texture), slice));
        }) else {
            return;
        };
        for y in 0..96 {
            for x in 0..240 {
                let got = shown.at(x, y);
                let (px, py) = (x / 4, y / 4);
                let border = !(2..58).contains(&px) || !(2..22).contains(&py);
                let stripe = if (px.wrapping_sub(2)) % 12 < 6 { GREEN } else { BLUE };
                let wanted = if border { RED } else { stripe };
                if smooth {
                    // Colours run into each other inside the picture, as
                    // light: together always as much. What is beside it, and
                    // a gap, would bring in white and black.
                    let light = |c: u8| (f32::from(c) / 255.0).powf(2.2);
                    let sum: f32 = got[..3].iter().map(|&c| light(c)).sum();
                    assert!((0.95..=1.05).contains(&sum), "({x}, {y}): {got:?}");
                } else {
                    assert_eq!(got, wanted, "({x}, {y})");
                }
            }
        }
    }
}

#[test]
fn a_stretched_slice_keeps_its_corners_and_turns_and_flips_whole() {
    let slice = d2::SpriteSlice::new(vec2(80.0, 40.0)).border(2.0);
    let Some(shown) = draw(false, |ctx, texture| {
        ctx.world.spawn((d2::Transform::at(Vec2::ZERO), frame(texture), slice));
        let turned = d2::Transform::at(vec2(140.0, 0.0)).rotated(std::f32::consts::FRAC_PI_2);
        ctx.world.spawn((turned, frame(texture), slice));
        let mut flipped = frame(texture);
        flipped.flip_x = true;
        ctx.world.spawn((d2::Transform::at(vec2(150.0, 0.0)), flipped, slice));
    }) else {
        return;
    };
    let read = |points: [(u32, u32); 5]| points.map(|(x, y)| shown.at(x, y));
    // Border, first stripe, second stripe, border, beside it.
    assert_eq!(
        read([(1, 20), (3, 20), (76, 20), (78, 20), (82, 20)]),
        [RED, GREEN, BLUE, RED, BLACK]
    );
    assert_eq!(
        read([(120, 1), (120, 3), (120, 76), (120, 78), (120, 82)]),
        [RED, GREEN, BLUE, RED, BLACK]
    );
    assert_eq!(
        read([(151, 20), (153, 20), (226, 20), (228, 20), (232, 20)]),
        [RED, BLUE, GREEN, RED, BLACK]
    );
}

#[test]
fn ui_images_repeat_their_edges_and_middle() {
    let Some(shown) = draw(false, |ctx, texture| {
        let root = ctx.ui.root().layout(UiLayout::fill()).id();
        let layout = UiLayout::fixed(120.0, 48.0);
        ctx.ui.panel(root).layout(layout).texture(texture, 0.0).tiled();
        ctx.ui.show_hud(root);
    }) else {
        return;
    };
    // The whole sheet, 32 x 16, again and again from the top left.
    for (x, wanted) in [
        (0, RED),
        (4, GREEN),
        (20, [255; 4]),
        (32, RED),
        (36, GREEN),
        (100, GREEN),
        (118, [255; 4]),
    ] {
        for y in [4, 20, 36] {
            assert_eq!(shown.at(x, y), wanted, "({x}, {y})");
        }
    }
    assert_eq!(shown.at(122, 4), BLACK);
}

#[test]
fn a_slice_drawn_in_aseprite_brings_its_border() {
    let json = r#"{"frames": [{"filename": "0", "frame": {"x":0,"y":0,"w":32,"h":16}, "rotated": false, "trimmed": false,
        "spriteSourceSize": {"x":0,"y":0,"w":32,"h":16}, "sourceSize": {"w":32,"h":16}, "duration": 100}],
        "meta": {"image": "sheet.png", "size": {"w":32,"h":16}, "scale": "1", "frameTags": [],
        "slices": [{"name": "Stone", "keys": [{"frame": 0, "bounds": {"x":0,"y":0,"w":16,"h":16},
            "center": {"x":2,"y":3,"w":10,"h":9}, "pivot": {"x":8,"y":16}}]}]}}"#;
    Game::new("aseprite", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(
            MemorySource::new("art")
                .with("sheet.png", sheet())
                .with("sheet.json", json),
        );
        let tiles = ctx.gfx.try_load_aseprite("sheet.json", false).unwrap();
        let (sprite, slice) = tiles.nine_slice("Stone", 0, None).unwrap();
        assert_eq!(sprite.region.unwrap().size(), vec2(16.0, 16.0));
        assert_eq!(sprite.pivot, vec2(0.5, 1.0));
        assert_eq!(
            slice,
            d2::SpriteSlice::new(vec2(16.0, 16.0)).borders(2.0, 3.0, 4.0, 4.0)
        );
        assert!(tiles.nine_slice("Wood", 0, None).is_none());
    });
}
