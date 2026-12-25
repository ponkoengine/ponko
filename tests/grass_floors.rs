//! Grass stays away from solid things that lie on its ground. Skipped where
//! there is no GPU.
#![cfg(all(feature = "embed", feature = "3d", feature = "physics3d"))]

use ponko::d3;
use ponko::look::Look;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};
use ponko::terrain::{Grass, TerrainFile};

#[path = "common/picture.rs"]
mod picture;

const SIDE: u32 = 200;

#[test]
fn grass_stays_away_from_a_floor_until_it_is_taken_away() {
    let Some((device, queue, gpu)) = picture::gpu() else {
        return;
    };
    let game = Game::new("Grass", 1, 1).physics3d(Vec3::ZERO);
    let mut game = game.embed(&gpu, SIDE, SIDE).unwrap();
    let ctx = game.ctx();
    ctx.show_look(Look::Flat, 0.0);
    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(0.0, 8.0, 0.0);
    camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    camera.fov_y = 1.0;
    let mut grass = Grass::default().blade(0.08, 0.4).colors(Color::RED, Color::RED);
    grass.match_ground = 0.0;
    grass.patch = vec2(40.0, 40.0);
    ctx.world.spawn((d3::Transform::default(), grass));
    // Boards of 2 x 2 m, as thin as a carpet, not on whole metres.
    let grey = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(0.3, 0.3, 0.3)));
    let boards = ctx.gfx.create_mesh(&MeshData::cube(1.0), grey);
    let at = |place: Vec3| d3::Transform {
        scale: vec3(2.0, 0.1, 2.0),
        ..d3::Transform::at(place)
    };
    let floor = ctx.world.spawn((at(vec3(0.3, 0.0, -0.4)), Model::new(boards)));

    // Red pixels of a hundred, on the floor and beside it.
    let red = |game: &mut ponko::embed::Embedded| {
        for _ in 0..4 {
            game.step(1.0 / 60.0, 1);
        }
        let shot = picture::picture(game, &device, &queue);
        let metre = SIDE as f32 / (2.0 * 8.0 * 0.5f32.tan());
        let share = |middle: Vec2, half: f32| {
            let (mut red, mut all) = (0, 0);
            for (i, p) in shot.pixels.iter().enumerate() {
                let pixel = vec2((i as u32 % SIDE) as f32, (i as u32 / SIDE) as f32) + 0.5;
                let at = (pixel - SIDE as f32 * 0.5) / metre;
                if (at - middle).abs().max_element() < half {
                    all += 1;
                    red += u32::from(p[0] > p[1].saturating_add(40));
                }
            }
            100 * red / all
        };
        (share(vec2(0.3, -0.4), 0.8), share(vec2(-2.5, 0.0), 0.8))
    };
    // Only a model: nothing says that it is solid.
    let (through, beside) = red(&mut game);
    assert!(
        through > 30 && beside > 30,
        "on the boards {through} %, beside {beside} %"
    );
    // With a collider it is a floor.
    let solid = d3::Collider::cuboid(Vec3::ONE);
    game.ctx().world.insert(floor, solid);
    let (through, beside) = red(&mut game);
    assert!(
        through == 0 && beside > 30,
        "on the floor {through} %, beside {beside} %"
    );
    // Where it was, grass grows again.
    game.ctx().world.insert(floor, at(vec3(-2.5, 0.0, 0.0)));
    let (before, now) = red(&mut game);
    assert!(before > 30 && now == 0, "where it was {before} %, where it is {now} %");
}

/// A house stands on a terrain, its floor even with the ground or a little in
/// it.
#[test]
fn grass_stays_away_from_a_floor_that_is_even_with_a_terrain() {
    let Some((device, queue, gpu)) = picture::gpu() else {
        return;
    };
    let game = Game::new("House", 1, 1).physics3d(Vec3::ZERO);
    let mut game = game.embed(&gpu, SIDE, SIDE).unwrap();
    let ctx = game.ctx();
    ctx.show_look(Look::Flat, 0.0);
    let ground = TerrainFile::spawn(ctx, "terrain/meadow.json", Vec3::ZERO).unwrap();
    // Where the meadow is flattest.
    let (place, height) = {
        let map = ctx.terrain(ground).unwrap();
        let heights = |at: Vec2| {
            let around = (0..25).map(|i| at + vec2((i % 5) as f32 * 0.7 - 1.4, (i / 5) as f32 * 0.7 - 1.4));
            let heights = around.map(|p| map.height_at(p.x, p.y).unwrap());
            heights.fold((f32::MAX, f32::MIN), |(low, high), h| (low.min(h), high.max(h)))
        };
        let places = (0..1000).map(|i| vec2(20.0 + (i % 40) as f32, 20.0 + (i / 40) as f32));
        let slope = |at: &Vec2| heights(*at).1 - heights(*at).0;
        let place = places.min_by(|a, b| slope(a).total_cmp(&slope(b))).unwrap();
        // The floor is in the ground here and over it there, by centimetres.
        let (low, high) = heights(place);
        assert!(high - low < 0.18, "it is {low} to {high} m high");
        (place, (low + high) / 2.0)
    };
    let middle = vec3(place.x, height, place.y);
    let camera = &mut ctx.scene3d.camera;
    camera.position = middle + Vec3::Y * 2.0;
    camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    camera.fov_y = 1.0;
    let mut grass = Grass::default().blade(0.08, 0.4).colors(Color::RED, Color::RED);
    grass.match_ground = 0.0;
    let floor = ctx.world.spawn((
        d3::Transform::at(middle - Vec3::Y * 0.5),
        d3::Collider::cuboid(vec3(12.0, 1.0, 12.0)),
    ));
    let red = |game: &mut ponko::embed::Embedded| {
        for _ in 0..4 {
            game.step(1.0 / 60.0, 1);
        }
        let shot = picture::picture(game, &device, &queue);
        let red = shot.pixels.iter().filter(|p| p[0] > p[1].saturating_add(40)).count();
        100 * red / shot.pixels.len()
    };
    let bare = red(&mut game);
    game.ctx().world.insert(ground, grass);
    let on_floor = red(&mut game);
    game.ctx().world.despawn(floor);
    let without = red(&mut game);
    assert!(
        on_floor == bare && without > bare + 30,
        "without grass {bare} %, on the floor {on_floor} %, without the floor {without} %"
    );
}
