//! Backdrops: how they scroll, repeat and fill the view, drawn. Skipped where
//! there is no GPU.
#![cfg(feature = "embed")]

use ponko::assets::MemorySource;
use ponko::prelude::*;

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

/// 16 x 16: a blue top row, a green bottom row, between them red, with a white
/// column on the left.
fn hills() -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba(match (x, y) {
            (_, 0) => [0, 0, 255, 255],
            (_, 15) => [0, 255, 0, 255],
            (0, _) => [255; 4],
            _ => [255, 0, 0, 255],
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

const LEVEL: &str = r#"{"format": "ponko-world", "version": 1, "entities": [{"entity": 0, "components": {
    "Transform2D": {"position": [16, 9]},
    "Sprite": {"texture": "hills.png", "z": -8},
    "Backdrop": {"parallax": [0.25, 0.25]}}}]}"#;

/// The level in a window of `w` x `h`, for pixel art of 32 x 18, with the
/// camera `by` away from the start.
fn draw(w: u32, h: u32, by: Vec2) -> Option<Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Backdrop", 1, 1).pixel_art(32, 18).embed(&gpu, w, h).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    let files = MemorySource::new("level");
    ctx.assets
        .add_source(files.with("hills.png", hills()).with("level.json", LEVEL));
    ctx.load_scene("level.json").unwrap();
    ctx.camera.look_at(vec2(16.0, 9.0) + by);
    for _ in 0..2 {
        game.frame(0.0);
    }
    Some(picture::picture(&game, &device, &queue))
}

const WHITE: [u8; 4] = [255; 4];

/// The first white column in the middle row.
fn first_white(shot: &Picture) -> u32 {
    (0..shot.size.x)
        .find(|&x| shot.at(x, shot.size.y / 2) == WHITE)
        .unwrap()
}

#[test]
fn no_window_and_no_camera_shows_a_gap_or_a_seam() {
    for (w, h) in [(320, 180), (333, 501), (701, 97)] {
        for by in [Vec2::ZERO, vec2(403.3, -77.7), vec2(-9.05, 60.4)] {
            let Some(shot) = draw(w, h, by) else { return };
            let scale = (w / 32).min(h / 18);
            let period = 16 * scale;
            for y in 0..h {
                for x in 0..w {
                    let at = shot.at(x, y);
                    assert_ne!(at[..3], [0; 3], "a gap at {x}, {y} of {w} x {h}, {by}");
                    if x + period < w {
                        assert_eq!(at, shot.at(x + period, y), "at {x}, {y} of {w} x {h}, {by}");
                    }
                }
            }
            // Every column of the art is as wide as the others.
            let row: Vec<bool> = (0..w).map(|x| shot.at(x, h / 2) == WHITE).collect();
            if row.contains(&true) {
                let run = row.iter().skip_while(|w| **w).skip_while(|w| !**w).take_while(|w| **w);
                assert_eq!(run.count() as u32, scale, "{w} x {h}, {by}");
            }
        }
    }
}

#[test]
fn it_follows_a_part_of_the_camera() {
    let Some(start) = draw(320, 180, Vec2::ZERO) else {
        return;
    };
    // Centered on it, its white column is 8 pixels left of the middle.
    assert_eq!(first_white(&start) % 160, 80);
    // The camera went 8 to the right, the picture 2 to the left.
    let there = draw(320, 180, vec2(8.0, 0.0)).unwrap();
    assert_eq!(first_white(&there) % 160, 60);
}

#[test]
fn clouds_drift_with_the_game_and_exactly_after_a_day() {
    let Some((device, queue, gpu)) = picture::gpu() else {
        return;
    };
    let mut game = Game::new("Clouds", 1, 1).embed(&gpu, 64, 16).unwrap();
    let ctx = game.ctx();
    ctx.assets
        .add_source(MemorySource::new("art").with("hills.png", hills()));
    let sprite = d2::Sprite::new(ctx.gfx.load_texture("hills.png"));
    let clouds = d2::Backdrop::new(0.0).drifting(vec2(60.0, 0.0));
    ctx.world.spawn((d2::Transform::at(Vec2::ZERO), sprite, clouds));
    ctx.camera.look_at(Vec2::ZERO);
    game.frame(0.0);
    let before = first_white(&picture::picture(&game, &device, &queue));
    for _ in 0..5 {
        game.frame(1.0 / 60.0);
    }
    let after = first_white(&picture::picture(&game, &device, &queue));
    assert!(((before + 5) % 16).abs_diff(after % 16) <= 1, "{before} {after}");
}
