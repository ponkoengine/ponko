//! The fixture of `web/smoke/pixel-art.mjs`: a chessboard of one-pixel
//! squares in a [`Game::pixel_art`] game. In any window, at any pixel density,
//! every square must be as large as the next on the screen, in two colors
//! without anything between them.
//!
//! `web/build.sh web_pixels` builds it; `cargo run --example web_pixels` opens
//! it in a window.

use ponko::d2::Transform;
use ponko::prelude::*;

use serde_json::json;

#[path = "common/web_smoke.rs"]
mod smoke;

fn main() {
    Game::new("Ponko: even pixels", 1280, 720)
        .pixel_art(320, 180)
        .system(|ctx: &mut Ctx| {
            let ticks = ctx.time.sim_tick();
            if let Some(mut smoke) = ctx.world.remove_resource::<smoke::Smoke>() {
                smoke.frame(ctx, ticks, json!({}));
                ctx.world.insert_resource(smoke);
            }
        })
        .setup(|ctx| {
            ctx.world.insert_resource(smoke::Smoke::new("web_pixels"));
            // Larger than the picture: a window may show more than it.
            let (w, h) = (640_u32, 480_u32);
            let squares = (0..w * h).flat_map(|i| {
                let light = if (i % w + i / w) % 2 == 0 { 255 } else { 0 };
                [light, light, light, 255]
            });
            let squares: Vec<u8> = squares.collect();
            let board = ctx.gfx.create_texture(w, h, &squares);
            ctx.world.spawn((Transform::at(vec2(160.0, 90.0)), Sprite::new(board)));
        })
        .run();
}
