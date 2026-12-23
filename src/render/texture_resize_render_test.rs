//! An image file saved at another size while the game runs, under the
//! handle it was loaded with: sprites, cells of a sheet, tile maps, the UI
//! and 3D materials show the new image. Through hot reload and a game's own
//! frame with the offscreen renderer; skips without a GPU.
use std::path::Path;
use std::time::Duration;

use super::render_test_support::offscreen_ctx;
use crate::ecs::Transform2D;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};
use crate::sheet::SpriteSheet;
use crate::tilemap::TileMap;
use crate::ui::{UiInput, UiLayout};

const SIZE: (u32, u32) = (96, 32);
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// A sheet of one column of 8 x 8 cells, a color each.
fn save(path: &Path, cells: &[[u8; 3]]) {
    let mut bytes = Vec::new();
    image::RgbaImage::from_fn(8, 8 * cells.len() as u32, |_, y| {
        let [r, g, b] = cells[(y / 8) as usize];
        image::Rgba([r, g, b, 255])
    })
    .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// The next frame's colors at `at`, each channel to full or nothing.
fn colors<const N: usize>(ctx: &mut Ctx, at: [(u32, u32); N]) -> [[u8; 3]; N] {
    let shot = std::env::temp_dir().join(format!("ponko-resize-shot-{}.png", std::process::id()));
    crate::systems::draw_tilemaps(ctx);
    crate::systems::draw_sprites(ctx);
    ctx.ui.frame(vec2(SIZE.0 as f32, SIZE.1 as f32), &UiInput::default());
    ctx.gfx.queue_screenshot(shot.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let image = image::open(&shot).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&shot);
    at.map(|(x, y)| {
        let [r, g, b, _] = image.get_pixel(x, y).0;
        [r, g, b].map(|c| if c > 127 { 255 } else { 0 })
    })
}

#[test]
fn an_image_saved_at_another_size_shows_everywhere_it_is_drawn() {
    let Some(mut ctx) = offscreen_ctx(SIZE) else { return };
    let dir = std::env::temp_dir().join(format!("ponko-resize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sheet.png");
    let name = file.to_str().unwrap().to_string();
    save(&file, &[RED, GREEN]);
    ctx.assets.watcher.set_on(true);
    ctx.gfx.clear_color = Color::BLACK;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;

    let texture = ctx.gfx.load_texture(&name);
    let sheet = SpriteSheet::new(texture, 8, 8);
    let corner = |sprite: Sprite| sprite.with_pivot(Vec2::ZERO);
    // The whole image, its second cell, and a map of its two cells.
    ctx.world
        .spawn((Transform2D::at(vec2(0.0, 0.0)), corner(Sprite::new(texture))));
    ctx.world
        .spawn((Transform2D::at(vec2(16.0, 0.0)), corner(sheet.sprite(1))));
    let mut map = TileMap::new(sheet, 1, 2);
    map.set(0, 0, Some(0));
    map.set(0, 1, Some(1));
    ctx.world.spawn((Transform2D::at(vec2(32.0, 0.0)), map));
    // The whole image in the UI, 24 pixels high whatever its size.
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    ctx.ui.image(root, texture).layout(UiLayout::fixed(8.0, 24.0));
    ctx.ui.show_hud(root);
    // And on a 3D box that fills the right half, seen from the front.
    let mut look = MaterialDesc::color(Color::WHITE);
    look.unlit = true;
    look.texture = Some(texture);
    let material = ctx.gfx.create_material(look);
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(1.0, 0.0, -1.5)), Model::new(mesh)));
    ctx.scene3d.camera.position = Vec3::ZERO;
    ctx.scene3d.camera.look_at(Vec3::NEG_Z);

    let shown = |ctx: &mut Ctx| {
        // The sprite's three cells; the cell sprite; the map's tiles.
        colors(ctx, [(12, 4), (12, 12), (12, 20), (20, 4), (36, 4), (36, 12)])
    };
    // The UI covers the whole-image sprite's left part: move the sprite out.
    ctx.world.query::<(&mut Transform2D, &Sprite)>().for_each(|(t, s)| {
        if s.region.is_none() {
            t.position.x = 9.0;
        }
    });
    assert_eq!(shown(&mut ctx), [RED, GREEN, BLACK, GREEN, RED, GREEN], "two cells");
    let ui = |ctx: &mut Ctx| colors(ctx, [(4, 2), (4, 10), (4, 22)]);
    assert_eq!(ui(&mut ctx), [RED, RED, GREEN], "two bands of twelve");
    let box_colors = |ctx: &mut Ctx| {
        let mut found = Vec::new();
        for y in 0..SIZE.1 {
            let [c] = colors(ctx, [(75, y)]);
            // Where two cells meet, filtering mixes them.
            if [RED, GREEN, BLUE].contains(&c) && found.last() != Some(&c) {
                found.push(c);
            }
        }
        found
    };
    assert_eq!(box_colors(&mut ctx), [RED, GREEN]);

    let reload = |ctx: &mut Ctx, cells: &[[u8; 3]], seconds: u64| {
        save(&file, cells);
        ctx.reload_changed_assets(web_time::Instant::now() + Duration::from_secs(seconds));
        assert_eq!(ctx.assets.reloaded_textures(), [texture]);
    };
    // The sheet gets a row: the cells it had stay.
    reload(&mut ctx, &[RED, GREEN, BLUE], 1);
    assert_eq!(shown(&mut ctx), [RED, GREEN, BLUE, GREEN, RED, GREEN]);
    assert_eq!(ui(&mut ctx), [RED, GREEN, BLUE], "three bands of eight");
    assert_eq!(box_colors(&mut ctx), [RED, GREEN, BLUE]);
    // It loses two: what is no longer there isn't drawn.
    reload(&mut ctx, &[BLUE], 2);
    assert_eq!(shown(&mut ctx), [BLUE, BLACK, BLACK, BLACK, BLUE, BLACK]);
    let _ = std::fs::remove_dir_all(dir);
}
