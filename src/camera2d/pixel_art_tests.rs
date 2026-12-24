//! `Game::pixel_art`: even pixels in any window, and sharp textures.

use super::*;
use crate::camera::CameraTarget;
use crate::d2::{FollowCamera, Transform};
use crate::prelude::*;
use crate::tilemap::TileMap;

#[test]
fn pixel_art_has_even_pixels_in_any_window_and_at_any_density() {
    let physical = [
        (1280, 720),
        (1920, 1080),
        (1000, 1000),
        (1367, 771),
        (2560, 1440),
        (200, 100),
    ];
    for (w, h) in physical {
        for density in [1.0, 1.25, 1.5, 2.0] {
            let pixels = Vec2::new(w as f32, h as f32);
            let mut c = Camera2D::new(Vec2::new(800.0, 600.0));
            c.set_pixel_art(PixelPerfect2D::new(320.0, 180.0));
            c.look_at(Vec2::new(100.37, -50.81));
            c.place(pixels / density, density);
            let what = format!("{w} x {h} at {density}");
            assert!(c.center().abs_diff_eq(Vec2::new(100.37, -50.81), 1e-3), "{what}");
            let on_screen = |art: Vec2| {
                let clip = c.view_proj().project_point3(art.extend(0.0)).truncate();
                (clip * Vec2::new(0.5, -0.5) + 0.5) * pixels
            };
            // Every art pixel begins on a whole physical pixel, and all
            // are as wide as the first.
            let scale = PixelPerfect2D::new(320.0, 180.0).scale(pixels);
            let first = on_screen(Vec2::ZERO);
            assert!(first.abs_diff_eq(first.round(), 0.01), "{what}: {first}");
            for i in 1..40 {
                let art = Vec2::splat(i as f32);
                assert!(on_screen(art).abs_diff_eq(first + art * scale, 0.01), "{what}");
            }
            if w >= 320 && h >= 180 {
                let shown = c.visible_rect().size();
                assert!(shown.cmpge(Vec2::new(319.99, 179.99)).all(), "{what}: {shown}");
            }
        }
    }
}

#[test]
fn a_pixel_art_window_that_grows_keeps_the_middle_and_the_games_own_zoom() {
    let mut c = Camera2D::new(Vec2::new(640.0, 360.0));
    c.set_pixel_art(PixelPerfect2D::new(320.0, 180.0));
    assert_eq!((c.zoom, c.position), (2.0, Vec2::ZERO), "the art's first screen");
    c.place(Vec2::new(1280.0, 720.0), 1.0);
    assert_eq!((c.zoom, c.position), (4.0, Vec2::ZERO));
    c.zoom *= 2.0; // the game looks closer
    c.place(Vec2::new(640.0, 360.0), 1.0);
    assert_eq!(c.zoom, 4.0);
}

fn level() -> String {
    format!("{}/tests/fixtures/tilemaps/level.tmx", env!("CARGO_MANIFEST_DIR"))
}

/// The filters of a file, a texture made in code and the level's tilesets.
fn filters(ctx: &mut Ctx) -> Vec<TextureFilter> {
    let mut textures = vec![
        ctx.gfx.load_texture("crab.png"),
        ctx.gfx.create_texture(1, 1, &[255; 4]),
    ];
    ctx.spawn_level(&level(), Vec2::ZERO).unwrap();
    let mut maps = ctx.world.query::<&TileMap>();
    textures.extend(maps.iter().map(|m| m.sheet.texture));
    assert!(textures.len() > 3, "tilesets with and without spacing");
    textures.iter().map(|&t| ctx.gfx.texture_filter(t)).collect()
}

#[test]
fn every_texture_is_sharp_in_pixel_art_and_an_exception_stays_one() {
    Game::new("smooth", 1, 1).run_headless_with(0, |ctx| {
        assert!(filters(ctx).iter().all(|&f| f == TextureFilter::Linear));
    });
    Game::new("sharp", 1, 1)
        .pixel_art(320, 180)
        .run_headless_with(0, |ctx| {
            assert!(filters(ctx).iter().all(|&f| f == TextureFilter::Nearest));
            let portrait = ctx.gfx.load_texture("crab.png");
            ctx.gfx.set_texture_filter(portrait, TextureFilter::Linear);
            assert_eq!(ctx.gfx.load_texture("crab.png"), portrait);
            assert_eq!(ctx.gfx.texture_filter(portrait), TextureFilter::Linear);
        });
}

#[test]
fn a_follow_camera_shows_the_art_at_its_size_and_the_hero_in_the_middle() {
    let world = Game::new("follow", 1280, 720)
        .pixel_art(320, 180)
        .setup(|ctx| {
            ctx.world.insert_resource(FollowCamera::default());
            ctx.world.spawn((Transform::at(vec2(500.3, 80.7)), CameraTarget));
        })
        .system(|ctx: &mut Ctx| {
            let shown = ctx.camera.visible_rect();
            ctx.world.insert_resource(shown);
        })
        .headless_frames(true)
        .run_headless(3);
    let shown = *world.resource::<Rect>();
    assert_eq!(shown.size(), vec2(320.0, 180.0));
    assert_eq!(shown.center(), vec2(500.0, 81.0), "from whole art pixels");
}

#[test]
fn a_game_that_scales_is_seen_whole_in_a_window_of_any_shape() {
    let mut c = Camera2D::new(Vec2::new(800.0, 600.0));
    c.set_drawn_for(Vec2::new(800.0, 600.0));
    assert_eq!((c.zoom, c.position), (1.0, Vec2::ZERO));
    let all = Rect::new(0.0, 0.0, 800.0, 600.0);
    for (w, h) in [(1600.0, 1200.0), (400.0, 900.0), (1900.0, 700.0)] {
        c.place(Vec2::new(w, h), 1.5);
        let seen = c.visible_rect();
        assert!(
            (seen.min - all.min).max_element() < 0.01 && (all.max - seen.max).max_element() < 0.01,
            "{seen:?}"
        );
        assert!(c.center().abs_diff_eq(all.center(), 0.01));
        let size = seen.size();
        assert!(
            (size.x - 800.0).abs() < 0.01 || (size.y - 600.0).abs() < 0.01,
            "as large as it fits"
        );
    }
}
