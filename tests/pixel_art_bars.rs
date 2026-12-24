//! Pixel art with bars: exactly the picture, in a window of any shape.
#![cfg(feature = "embed")]

use ponko::prelude::*;
use ponko::ui::UiLayout;

#[path = "common/picture.rs"]
mod picture;

const ART: Vec2 = vec2(32.0, 18.0);

#[test]
fn the_picture_is_exactly_what_the_art_is_drawn_for_in_every_window() {
    for (w, h) in [(100, 70), (137, 77), (33, 200), (320, 180), (641, 361)] {
        Game::new("Bars", w, h)
            .pixel_art(32, 18)
            .with_bars(Color::BLACK)
            .run_headless_with(0, |ctx| {
                let camera = &ctx.camera;
                assert_eq!(camera.visible_rect(), Rect::new(0.0, 0.0, ART.x, ART.y));
                let r = camera.screen_rect();
                assert_eq!(r.size(), ART * camera.zoom);
                let (left, right) = (r.min, ctx.window_size() - r.max);
                assert!((left - right).abs().max_element() <= 1.0, "in the middle: {r:?}");
                // The pointer finds the world where it is drawn.
                assert_eq!(camera.screen_to_world(r.min), Vec2::ZERO);
                assert_eq!(camera.screen_to_world(r.max), ART);
            });
    }
}

#[test]
fn a_window_smaller_than_the_art_is_all_picture() {
    let game = Game::new("Bars", 20, 40).pixel_art(32, 18).with_bars(Color::BLACK);
    game.run_headless_with(0, |ctx| {
        assert_eq!(ctx.camera.screen_rect(), Rect::new(0.0, 11.0, 20.0, 18.0));
    });
}

#[test]
fn a_game_that_isnt_pixel_art_grows_with_the_window_between_bars() {
    let Some((_, _, gpu)) = picture::gpu() else { return };
    let game = Game::new("Bars", 1, 1).with_bars(Color::BLACK);
    let mut game = game.embed(&gpu, 80, 45).unwrap();
    for (w, h, r) in [
        (160, 90, Rect::new(0.0, 0.0, 160.0, 90.0)),
        (100, 90, Rect::new(0.0, 17.0, 100.0, 56.0)),
        (200, 45, Rect::new(60.0, 0.0, 80.0, 45.0)),
    ] {
        game.resize(w, h, 1.0);
        let camera = &game.ctx().camera;
        assert_eq!(camera.screen_rect(), r);
        let seen = camera.visible_rect();
        assert!((seen.size() - vec2(80.0, 45.0)).abs().max_element() < 0.5, "{seen:?}");
    }
}

#[test]
fn split_screen_divides_the_picture() {
    let game = Game::new("Bars", 100, 70).pixel_art(32, 18).with_bars(Color::BLACK);
    game.run_headless_with(1, |ctx| {
        ctx.camera.rect = ponko::camera::Viewport::split(2, 0);
        let mut second = ctx.camera;
        second.rect = ponko::camera::Viewport::split(2, 1);
        ctx.views2d.push(d2::View::new(second));
        assert_eq!(ctx.camera.screen_rect(), Rect::new(2.0, 8.0, 48.0, 54.0));
        assert_eq!(second.screen_rect(), Rect::new(50.0, 8.0, 48.0, 54.0));
    });
}

#[test]
fn bars_cover_the_world_and_the_hud_is_in_the_picture() {
    let Some((device, queue, gpu)) = picture::gpu() else {
        return;
    };
    let game = Game::new("Bars", 1, 1).pixel_art(32, 18).with_bars(Color::RED);
    let mut game = game.embed(&gpu, 100, 70).unwrap();
    let ctx = game.ctx();
    // The world goes on in all directions.
    let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
    let huge = d2::Transform::at(ART / 2.0).scaled(500.0);
    ctx.world.spawn((huge, d2::Sprite::new(white)));
    let corner = UiLayout::fixed(6.0, 6.0);
    let hud = ctx.ui.root().layout(corner).background(Color::BLUE).id();
    ctx.ui.show_hud(hud);
    for _ in 0..2 {
        game.frame(1.0 / 60.0);
    }
    let shot = picture::picture(&game, &device, &queue);
    // Scale 3: 96 x 54 from (2, 8).
    let (red, white, blue) = ([255, 0, 0], [255; 3], [0, 0, 255]);
    let at = |x, y| [shot.at(x, y)[0], shot.at(x, y)[1], shot.at(x, y)[2]];
    assert_eq!([at(1, 35), at(98, 35), at(50, 7), at(50, 62)], [red; 4]);
    assert_eq!([at(97, 35), at(50, 61), at(50, 20)], [white; 3]);
    // Its corners are soft.
    assert_eq!([at(2, 10), at(7, 11), at(4, 8), at(5, 13)], [blue; 4]);
    assert_eq!([at(8, 10), at(4, 14)], [white; 2]);
}
