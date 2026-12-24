//! What covers what among sprites at the same `z`, drawn. Skipped where there
//! is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::prelude::*;
use ponko::tilemap::TileMap;

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// 120 x 80 pixels after `setup`, which gets a white texture of one pixel.
fn draw(setup: impl FnOnce(&mut Ctx, Texture)) -> Option<Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Order", 1, 1).embed(&gpu, 120, 80).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
    setup(ctx, white);
    game.frame(0.0);
    game.frame(0.02);
    Some(picture::picture(&game, &device, &queue))
}

fn block(ctx: &mut Ctx, white: Texture, rect: [f32; 4], color: Color) -> Entity {
    let [x, y, w, h] = rect;
    let place = d2::Transform::at(vec2(x, y)).stretched(vec2(w, h));
    ctx.world.spawn((place, d2::Sprite::new(white).with_color(color)))
}

#[test]
fn sprites_with_the_same_z_keep_their_order_when_others_go_and_when_memory_is_sorted() {
    // Blocks that overlap, spawned from left to right, each covering the one
    // before it, between others that go again.
    let scene = |despawn: bool, sort: bool| {
        draw(|ctx, white| {
            let mut gone = Vec::new();
            for i in 0..10 {
                gone.push(block(ctx, white, [-500.0, 0.0, 4.0, 4.0], Color::WHITE));
                let color = [Color::RED, Color::GREEN, Color::BLUE][i % 3];
                block(ctx, white, [10.0 + i as f32 * 10.0, 40.0, 20.0, 40.0], color);
            }
            if despawn {
                for e in gone {
                    ctx.world.despawn(e);
                }
            }
            if sort {
                // As the spatial grid does, here from right to left.
                ctx.world.sort_by::<d2::Transform>(|t| (1000.0 - t.position.x) as u64);
            }
        })
    };
    let (Some(before), Some(after), Some(sorted)) = (scene(false, false), scene(true, false), scene(true, true)) else {
        return;
    };
    for i in 0..10u32 {
        let color = [RED, GREEN, BLUE][i as usize % 3];
        let x = 5 + i * 10;
        assert_eq!(before.at(x, 40), color, "block {i}");
        assert_eq!(after.at(x, 40), color, "block {i} after despawns");
        assert_eq!(sorted.at(x, 40), color, "block {i} sorted in memory");
    }
}

#[test]
fn a_sprite_that_gets_another_component_stays_where_it_was() {
    let Some(shown) = draw(|ctx, white| {
        let low = block(ctx, white, [30.0, 40.0, 40.0, 40.0], Color::RED);
        let middle = block(ctx, white, [50.0, 40.0, 40.0, 40.0], Color::GREEN);
        block(ctx, white, [70.0, 40.0, 40.0, 40.0], Color::BLUE);
        ctx.world.insert(low, ponko::render::BlendMode::Alpha);
        ctx.world.insert(middle, ponko::camera::RenderLayers::DEFAULT);
    }) else {
        return;
    };
    assert_eq!(shown.at(25, 40), RED);
    assert_eq!(shown.at(40, 40), GREEN, "over the first");
    assert_eq!(shown.at(60, 40), BLUE, "the last is on top");
}

#[test]
fn who_stands_lower_covers_who_is_further_up() {
    let Some(shown) = draw(|ctx, white| {
        ctx.gfx.set_y_sort(0.0, true);
        // The one in front is spawned first; its hat is small and high up,
        // and still in front of the one behind.
        let front = block(ctx, white, [30.0, 40.0, 20.0, 40.0], Color::RED);
        let hat = block(ctx, white, [30.0, 24.0, 10.0, 4.0], Color::BLUE);
        ctx.world.set_parent(hat, front).unwrap();
        block(ctx, white, [35.0, 25.0, 20.0, 40.0], Color::GREEN);
        // The feet of the left one are where its pivot is.
        let place = d2::Transform::at(vec2(80.0, 30.0)).stretched(vec2(20.0, 40.0));
        let high = d2::Sprite::new(white)
            .with_color(Color::RED)
            .with_pivot(vec2(0.5, 0.25));
        ctx.world.spawn((place, high));
        block(ctx, white, [90.0, 30.0, 20.0, 20.0], Color::GREEN);
        // Another depth is drawn as always.
        ctx.world.spawn((
            d2::Transform::at(vec2(110.0, 40.0)).stretched(vec2(10.0, 10.0)),
            d2::Sprite::new(white).with_color(Color::RED).with_z(1.0),
        ));
        ctx.world.spawn((
            d2::Transform::at(vec2(110.0, 38.0)).stretched(vec2(10.0, 10.0)),
            d2::Sprite::new(white).with_color(Color::BLUE).with_z(1.0),
        ));
    }) else {
        return;
    };
    assert_eq!(shown.at(32, 40), RED, "the lower one is in front");
    assert_eq!(shown.at(30, 24), BLUE, "with its hat");
    assert_eq!(shown.at(43, 15), GREEN, "the other behind it");
    assert_eq!(shown.at(85, 35), GREEN, "stands lower than the other's pivot");
    assert_eq!(shown.at(110, 40), BLUE, "not sorted by y");
}

#[test]
fn one_walks_behind_tall_tiles_and_in_front_of_them() {
    let Some(shown) = draw(|ctx, white| {
        ctx.gfx.set_y_sort(0.0, true);
        // Two trees 40 high on cells of 20: their feet are at y 60.
        let mut trees = TileMap::new(SpriteSheet::new(white, 1, 1), 6, 4);
        trees.tile_size = Vec2::splat(20.0);
        trees.image_rect = Some(Rect {
            min: vec2(0.0, -20.0),
            max: vec2(20.0, 20.0),
        });
        trees.color = Color::GREEN;
        trees.set(1, 2, Some(0));
        trees.set(4, 2, Some(0));
        ctx.world.spawn((d2::Transform::at(Vec2::ZERO), trees));
        block(ctx, white, [30.0, 45.0, 10.0, 20.0], Color::RED);
        block(ctx, white, [90.0, 55.0, 10.0, 20.0], Color::RED);
    }) else {
        return;
    };
    assert_eq!(shown.at(30, 45), GREEN, "behind the left tree");
    assert_eq!(shown.at(90, 55), RED, "in front of the right one");
    assert_eq!(shown.at(90, 30), GREEN, "whose top is seen");
}
