//! Tiles drawn from a sheet show their own frame and nothing else: no line
//! of the neighboring frame's color and no gap between two tiles, at any
//! camera position and zoom, for small and large sheets, sharp and smooth,
//! plain and flipped. Skips without a GPU.

use super::render_test_support::gpu;
use super::sprite_material_render_test::Rig;
use crate::prelude::*;
use crate::tilemap::TileMap;

const SIZE: (u32, u32) = (200, 120);
const TILE: u32 = 16;

/// A `side` x `side` sheet of green 16-pixel tiles with a red one in the
/// middle; returns its pixels and the red tile's frame.
fn sheet(side: u32) -> (Vec<u8>, u16) {
    let columns = side / TILE;
    let at = columns / 2;
    let mut rgba = [0, 255, 0, 255].repeat((side * side) as usize);
    for y in at * TILE..(at + 1) * TILE {
        for x in at * TILE..(at + 1) * TILE {
            let i = ((y * side + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    (rgba, (at * columns + at) as u16)
}

#[test]
fn tiles_show_no_line_of_their_neighbors_and_no_gap() {
    let Some(mut rig) = Rig::new(gpu()) else { return };
    let mut bad = Vec::new();
    let most = rig.device.limits().max_texture_dimension_2d;
    for side in [48, 1024, 4096].map(|side: u32| side.min(most)) {
        let (rgba, red) = sheet(side);
        for filter in [wgpu::FilterMode::Nearest, wgpu::FilterMode::Linear] {
            let id = rig.texture_filtered(side, side, &rgba, filter);
            for flipped in [false, true] {
                let mut ctx = Ctx::new(1.0 / 60.0, vec2(SIZE.0 as f32, SIZE.1 as f32));
                let texture = Texture::new(id, side, side);
                let mut map = TileMap::new(SpriteSheet::new(texture, TILE, TILE), 16, 16);
                for i in 0..256 {
                    let flip = if flipped { (i * 5 % 8) as u8 } else { 0 };
                    map.set_flipped(i % 16, i / 16, Some(red), flip);
                }
                ctx.world.spawn((crate::d2::Transform::at(vec2(-130.3, -127.7)), map));
                for zoom in [2.0, 2.7, 3.0] {
                    ctx.camera.zoom = zoom;
                    for step in 0..12 {
                        ctx.camera.position = vec2(3.37, 5.21) + vec2(0.31, 0.17) * step as f32;
                        ctx.gfx.draw_list.clear();
                        crate::tilemap::draw_tilemaps(&mut ctx);
                        let view_proj = ctx.camera.view_proj();
                        let pixels = rig.render_list(SIZE, &mut ctx.gfx.draw_list, view_proj);
                        let wrong = pixels.as_chunks().0.iter().filter(|p| **p != [255, 0, 0, 255]).count();
                        if wrong > 0 {
                            bad.push((side, filter, flipped, zoom, step, wrong));
                        }
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "wrong pixels: {bad:?}");
}
